pub use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};
use crate::core::file_snapshot::EntryKind;
pub use crate::core::paths::{
    detect_paste_conflicts, is_filesystem_root, is_same_or_child, normalize_lexical,
    normalize_roots, unique_path,
};
use crate::platform::paths::name_key;
#[cfg(not(target_os = "macos"))]
pub use crate::platform::elevation::{build_root_copy_args, build_root_delete_args};
pub use crate::platform::elevation::{
    elevation_label, run_root_copy, run_root_delete, run_root_move,
};
pub use crate::platform::fs_ops::{is_btrfs, safe_rename, same_path};

use crossbeam_channel::{unbounded, RecvTimeoutError};
use crate::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationProgress, OperationReporter,
    OperationResult, ProgressCallback,
};
use crate::platform::copier::{
    cancelled_error, make_dir_at, open_dir_beneath, open_dir_no_symlinks, open_source_guarded,
    publish_tmpfile, remove_file_at_checked, rename_noreplace, NativeCopier,
};
use crate::platform::fs_ops::{
    atomic_replace, check_exact_path, file_mode, file_snapshot_from_metadata,
    file_snapshot_with_id, is_link_or_reparse, scan_dir, set_owner_rw_permissions, volume_id,
};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

use crate::core::parallel::{for_each_batched, MAX_PARALLEL};

/// Intercala os arquivos de pastas diferentes (round-robin por pasta-pai, mantendo a ordem dentro
/// de cada pasta). Criar/renomear/apagar arquivos na MESMA pasta é serializado pelo kernel
/// (trava `i_rwsem` do diretório, ext4/btrfs/XFS); com as pastas intercaladas, as N threads
/// trabalham em pastas diferentes ao mesmo tempo. Medido: 2× mais rápido em 40 mil arquivos pequenos.
fn interleave_by_parent(files: Vec<PlannedFile>) -> Vec<PlannedFile> {
    use std::collections::HashMap;
    if files.len() < 2 {
        return files;
    }
    let total = files.len();
    let mut slots: HashMap<PathBuf, usize> = HashMap::new();
    let mut groups: Vec<std::collections::VecDeque<PlannedFile>> = Vec::new();
    for f in files {
        let parent = f.source.parent().map(Path::to_path_buf).unwrap_or_default();
        let idx = *slots.entry(parent).or_insert_with(|| {
            groups.push(std::collections::VecDeque::new());
            groups.len() - 1
        });
        groups[idx].push_back(f);
    }
    if groups.len() == 1 {
        return groups.pop().map(Vec::from).unwrap_or_default();
    }
    let mut out = Vec::with_capacity(total);
    while out.len() < total {
        for g in groups.iter_mut() {
            if let Some(f) = g.pop_front() {
                out.push(f);
            }
        }
    }
    out
}

/// Máximo de mensagens de erro detalhadas mantidas em memória por operação.
pub const MAX_ERROR_MESSAGES: usize = 2_000;

#[derive(Debug, Clone)]
pub struct PlannedFile {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub snapshot: FileSnapshot,
    pub conflict_mode: CopyConflictMode,
    pub existing_target: Option<FileSnapshot>,
}

#[derive(Debug, Clone)]
pub struct PlannedDirectory {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub mode: u32,
}

#[derive(Debug, Clone)]
struct OperationPlan {
    files: Vec<PlannedFile>,
    directories: Vec<PlannedDirectory>,
    /// The selected items, normalized (the delete opens folders beneath them).
    roots: Vec<PathBuf>,
}

/// Strictly two-stage file operation engine:
/// 1. Complete manifest scan with 1..=32 scanners (zero writes/deletes before the barrier).
/// 2. Bounded execution with 1..=32 dedicated workers (a copied file only appears complete;
///    deletions in folder-sized units, then empty folders bottom-up).
pub struct FileOperationService;

impl FileOperationService {
    #[allow(clippy::too_many_arguments)]
    pub fn copy<F>(
        paths: &[PathBuf],
        destination: &Path,
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        conflict_mode: CopyConflictMode,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        Self::run(
            paths,
            Some(normalize_lexical(destination)),
            scanners,
            workers,
            cancel,
            refresh_interval_seconds,
            conflict_mode,
            cb,
        )
    }

    pub fn delete<F>(
        paths: &[PathBuf],
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        Self::run(
            paths,
            None,
            scanners,
            workers,
            cancel,
            refresh_interval_seconds,
            CopyConflictMode::Rename,
            cb,
        )
    }

    /// Move itens para `destination`.
    ///
    /// * Mesmo sistema de arquivos e nome livre (ou "Copiar com outro nome") → `renameat2(RENAME_NOREPLACE)`,
    ///   instantâneo e atômico, sem copiar dados.
    /// * Outro disco, ou mescla com "Substituir" → cópia segura em 2 etapas (motor paralelo) e, SOMENTE se
    ///   a cópia terminar sem nenhum erro e sem cancelamento, exclusão das origens pelo mesmo inventário
    ///   da cópia: arquivos criados ou alterados na origem no meio do caminho ficam onde estão.
    #[allow(clippy::too_many_arguments)]
    pub fn move_items<F>(
        paths: &[PathBuf],
        destination: &Path,
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        conflict_mode: CopyConflictMode,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let started = std::time::Instant::now();
        let dest = normalize_lexical(destination);
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        let mut errors: Vec<String> = Vec::new();
        let mut renamed: u64 = 0;
        let mut slow: Vec<PathBuf> = Vec::new();
        let mut reserved = HashSet::<PathBuf>::new();
        // Destinos que esta operação já criou ao renomear: a cópia dos itens restantes não pode
        // tratá-los como "já existia" e substituí-los.
        let mut moved = HashSet::<PathBuf>::new();

        let dest_dev = match fs::metadata(&dest) {
            Ok(m) if m.is_dir() => Some(volume_id(&dest, &m)),
            Ok(_) => {
                errors.push(tf!("{}: o destino não é uma pasta.", "{}: the destination is not a folder.", dest.display()));
                None
            }
            Err(err) => {
                errors.push(format!("{}: {err}", dest.display()));
                None
            }
        };

        if dest_dev.is_some() {
            for src in normalize_roots(paths) {
                if cancel.is_cancelled() {
                    break;
                }
                let res: io::Result<bool> = (|| {
                    if is_filesystem_root(&src) {
                        return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("Não é permitido mover a raiz de uma unidade.", "Moving the root of a drive is not allowed.")));
                    }
                    check_exact_path(&src)?;
                    check_exact_path(&dest)?;
                    let meta = fs::symlink_metadata(&src)?;
                    if meta.is_dir() && is_same_or_child(&dest, &src) {
                        return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("O destino não pode ser a própria origem nem uma subpasta dela.", "The destination cannot be the source itself or one of its subfolders.")));
                    }
                    if src.parent() == Some(dest.as_path()) {
                        return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("O item já está na pasta de destino.", "The item is already in the destination folder.")));
                    }
                    let name = src.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, t!("Nome de origem inválido.", "Invalid source name.")))?;
                    let mut target = dest.join(name);
                    let exists = fs::symlink_metadata(&target).is_ok() || reserved.contains(&name_key(&target));
                    if exists {
                        if conflict_mode == CopyConflictMode::Replace {
                            return Ok(false); // mescla segura pelo motor de cópia
                        }
                        target = unique_path(&target, meta.is_dir(), &mut reserved);
                    }
                    reserved.insert(name_key(&target));
                    if Some(volume_id(&src, &meta)) != dest_dev {
                        return Ok(false);
                    }
                    match rename_noreplace(&src, &target) {
                        Ok(()) => {
                            moved.insert(name_key(&target));
                            Ok(true)
                        }
                        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => Ok(false),
                        Err(e) => Err(e),
                    }
                })();
                match res {
                    Ok(true) => renamed += 1,
                    Ok(false) => slow.push(src.clone()),
                    Err(err) => errors.push(format!("{}: {err}", src.display())),
                }
            }
        }

        let mut final_progress = OperationProgress {
            phase: OperationPhase::Completed,
            total_files: renamed,
            total_directories: 0,
            total_bytes: 0,
            completed_files: renamed,
            completed_directories: 0,
            completed_bytes: 0,
            in_flight_bytes: 0,
            errors: errors.len() as u64,
            bytes_per_second: 0.0,
            files_per_second: 0.0,
            elapsed: started.elapsed(),
            current_file: String::new(),
        };
        let mut cancelled = cancel.is_cancelled();

        if !slow.is_empty() && !cancelled {
            let cb_copy = cb.clone();
            let mut plan = None;
            let copy_res = Self::run_keeping_plan(&slow, Some(dest.clone()), scanners, workers, cancel.clone(), refresh_interval_seconds, conflict_mode, cb_copy, Some(&mut plan), moved);
            cancelled = copy_res.cancelled;
            let copy_ok = copy_res.errors.is_empty() && copy_res.final_progress.errors == 0 && !copy_res.cancelled;
            errors.extend(copy_res.errors);
            final_progress = copy_res.final_progress;
            final_progress.completed_files += renamed;
            final_progress.total_files += renamed;
            if copy_ok && let Some(plan) = plan {
                // Apaga só o que foi inventariado e copiado, conferindo cada arquivo com o inventário:
                // um arquivo criado ou alterado na origem durante a cópia fica (e a pasta dele também).
                let del_res = Self::delete_from_plan(plan, workers, cancel.clone(), refresh_interval_seconds, cb.clone());
                cancelled = del_res.cancelled;
                errors.extend(del_res.errors.into_iter().map(|e| tf!("(origem não removida) {e}", "(source not removed) {e}")));
                final_progress.errors += del_res.final_progress.errors;
            } else if !cancelled {
                errors.push(t!("A cópia teve ocorrências: as origens foram mantidas intactas (nada foi apagado).", "The copy had issues: the sources were kept intact (nothing was deleted).").to_string());
            }
        }

        final_progress.phase = if cancelled { OperationPhase::Cancelled } else { OperationPhase::Completed };
        final_progress.elapsed = started.elapsed();
        final_progress.errors = final_progress.errors.max(errors.len() as u64);
        if let Some(ref f) = cb {
            f(final_progress.clone());
        }
        OperationResult {
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled,
            errors,
            final_progress,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        paths: &[PathBuf],
        destination: Option<PathBuf>,
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        conflict_mode: CopyConflictMode,
        callback: Option<ProgressCallback>,
    ) -> OperationResult {
        Self::run_keeping_plan(paths, destination, scanners, workers, cancel, refresh_interval_seconds, conflict_mode, callback, None, HashSet::new())
    }

    /// `run`; numa cópia, `keep_plan` recebe o inventário usado (para apagar exatamente o que foi copiado)
    /// e `taken` são os nomes de destino que quem chamou já ocupou nesta mesma operação.
    #[allow(clippy::too_many_arguments)]
    fn run_keeping_plan(
        paths: &[PathBuf],
        destination: Option<PathBuf>,
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        conflict_mode: CopyConflictMode,
        callback: Option<ProgressCallback>,
        keep_plan: Option<&mut Option<OperationPlan>>,
        taken: HashSet<PathBuf>,
    ) -> OperationResult {
        let job = crate::parallel::IoJob::start();
        let scanners = job.budget(scanners);
        let workers = job.budget(workers);
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let metrics = Arc::new(OperationMetrics::new());

        // Proteção contra estouro de memória: milhões de falhas (ex.: disco cheio, permissão negada)
        // não podem gerar milhões de mensagens. Guarda as primeiras MAX_ERROR_MESSAGES e só conta o resto.
        let record_error = {
            let errors = Arc::clone(&errors);
            let metrics = Arc::clone(&metrics);
            move |path: &Path, err: &io::Error| {
                metrics.error();
                let mut guard = errors.lock().unwrap();
                if guard.len() < MAX_ERROR_MESSAGES {
                    guard.push(format!("{}: {err}", path.display()));
                }
            }
        };

        let mut reporter =
            OperationReporter::start(Arc::clone(&metrics), callback, refresh_interval_seconds);

        let mut cancelled = false;
        if cancel.is_cancelled() {
            cancelled = true;
        } else {
            match Self::scan(
                paths,
                destination.as_deref(),
                scanners,
                conflict_mode,
                taken,
                &metrics,
                &record_error,
                &cancel,
            ) {
                Err(_) if cancel.is_cancelled() => cancelled = true,
                Err(err) => {
                    record_error(Path::new(t!("Operação", "Operation")), &err);
                }
                Ok(mut plan) => {
                    // STRICT STAGE BARRIER: no destination folder, temp file, or delete occurs before here.
                    if cancel.is_cancelled() {
                        cancelled = true;
                    } else {
                        metrics.set_phase(OperationPhase::Preparing);
                        reporter.publish();
                        if cancel.is_cancelled() {
                            cancelled = true;
                        } else if let Some(ref dest) = destination {
                            if (!plan.files.is_empty() || !plan.directories.is_empty())
                                && let Err(err) = validate_destination_path(dest, true)
                                    .and_then(|_| fs::create_dir_all(dest))
                                    .and_then(|_| validate_destination_path(dest, true))
                            {
                                record_error(dest, &err);
                            }
                            // Criação paralela das pastas de destino, nível por nível (o pai sempre
                            // existe antes dos filhos), sem clonar o manifesto.
                            let mut by_depth: BTreeMap<usize, Vec<&Path>> = BTreeMap::new();
                            for dir in &plan.directories {
                                if let Some(t) = dir.target.as_deref() {
                                    by_depth.entry(t.components().count()).or_default().push(t);
                                }
                            }
                            for (_depth, level) in by_depth {
                                if cancel.is_cancelled() {
                                    cancelled = true;
                                    break;
                                }
                                for_each_batched(
                                    &level,
                                    workers,
                                    16,
                                    &cancel,
                                    "gt-mkdir",
                                    || (),
                                    |_, target| {
                                        match create_destination_dir(target) {
                                            Ok(()) => metrics.complete_directory(),
                                            Err(err) => record_error(target, &err),
                                        }
                                    },
                                );
                            }
                            if !cancelled && !cancel.is_cancelled() {
                                metrics.set_phase(OperationPhase::Copying);
                                reporter.publish();
                                Self::copy_plan(
                                    &mut plan,
                                    workers,
                                    &metrics,
                                    &record_error,
                                    &cancel,
                                );
                                if cancel.is_cancelled() {
                                    cancelled = true;
                                }
                            }
                            if let Some(out) = keep_plan {
                                *out = Some(plan);
                            }
                        } else {
                            metrics.set_phase(OperationPhase::Deleting);
                            reporter.publish();
                            Self::delete_plan(&mut plan, workers, &metrics, &record_error, &cancel);
                            if cancel.is_cancelled() {
                                cancelled = true;
                            }
                        }
                    }
                }
            }
        }

        reporter.stop();
        metrics.set_phase(if cancelled || cancel.is_cancelled() {
            OperationPhase::Cancelled
        } else {
            OperationPhase::Completed
        });
        let final_progress = reporter.publish();
        let error_list = std::mem::take(&mut *errors.lock().unwrap());
        OperationResult {
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled: cancelled || cancel.is_cancelled(),
            errors: error_list,
            final_progress,
        }
    }

    /// Exclusão a partir de um inventário já feito (a etapa final de mover entre discos).
    fn delete_from_plan(
        mut plan: OperationPlan,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        callback: Option<ProgressCallback>,
    ) -> OperationResult {
        let workers = workers.clamp(1, MAX_PARALLEL);
        let errors = Arc::new(Mutex::new(Vec::<String>::new()));
        let metrics = Arc::new(OperationMetrics::new());
        let record_error = {
            let errors = Arc::clone(&errors);
            let metrics = Arc::clone(&metrics);
            move |path: &Path, err: &io::Error| {
                metrics.error();
                let mut guard = errors.lock().unwrap();
                if guard.len() < MAX_ERROR_MESSAGES {
                    guard.push(format!("{}: {err}", path.display()));
                }
            }
        };
        // A cópia pode ter intercalado as pastas; a exclusão trabalha com cada pasta junta.
        plan.files.sort_by(|a, b| a.source.parent().cmp(&b.source.parent()));
        for f in &plan.files {
            metrics.found_file(f.snapshot.len, "");
        }
        for _ in &plan.directories {
            metrics.found_directory("");
        }
        let mut reporter = OperationReporter::start(Arc::clone(&metrics), callback, refresh_interval_seconds);
        if !cancel.is_cancelled() {
            metrics.set_phase(OperationPhase::Deleting);
            reporter.publish();
            Self::delete_plan(&mut plan, workers, &metrics, &record_error, &cancel);
        }
        reporter.stop();
        let cancelled = cancel.is_cancelled();
        metrics.set_phase(if cancelled { OperationPhase::Cancelled } else { OperationPhase::Completed });
        let final_progress = reporter.publish();
        let error_list = std::mem::take(&mut *errors.lock().unwrap());
        OperationResult {
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled,
            errors: error_list,
            final_progress,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn scan<E>(
        paths: &[PathBuf],
        destination: Option<&Path>,
        scanners: usize,
        conflict_mode: CopyConflictMode,
        mut reserved: HashSet<PathBuf>,
        metrics: &Arc<OperationMetrics>,
        record_error: &E,
        cancel: &CancelToken,
    ) -> io::Result<OperationPlan>
    where
        E: Fn(&Path, &io::Error) + Send + Sync + Clone + 'static,
    {
        let roots = normalize_roots(paths);
        let roots_arc = Arc::new(roots.clone());
        let planned_files = Arc::new(Mutex::new(Vec::<PlannedFile>::new()));
        let planned_dirs = Arc::new(Mutex::new(Vec::<PlannedDirectory>::new()));

        let (tx, rx) = unbounded::<Option<ScanJob>>();
        let pending = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));

        let protect_selected_source = |target: &Path| -> io::Result<()> {
            if conflict_mode == CopyConflictMode::Replace
                && roots.iter().any(|src| is_same_or_child(target, src))
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    t!("O destino coincide com uma origem selecionada ou está dentro dela. A origem foi preservada; use Copiar com outro nome.", "The destination matches a selected source or is inside it. The source was preserved; use Copy with another name."),
                ));
            }
            Ok(())
        };

        for source in &roots {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let result: io::Result<()> = (|| {
                if is_filesystem_root(source) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        t!("Selecione uma pasta dentro da unidade, não a raiz do sistema de arquivos.", "Select a folder inside the drive, not the root of the file system."),
                    ));
                }
                check_exact_path(source)?;
                let meta = fs::symlink_metadata(source)?;
                reject_symlink(&meta)?;
                let is_dir = meta.is_dir();
                let target = if let Some(dest) = destination {
                    check_exact_path(dest)?;
                    if is_dir && is_same_or_child(dest, source) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!("O destino não pode ser a própria origem nem uma subpasta dela.", "The destination cannot be the source itself or one of its subfolders."),
                        ));
                    }
                    let file_name = source.file_name().ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, t!("Nome de origem inválido.", "Invalid source name."))
                    })?;
                    let candidate = dest.join(file_name);
                    if conflict_mode == CopyConflictMode::Replace && same_path(source, &candidate) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!("A origem e o destino são o mesmo caminho. Use Copiar com outro nome para criar uma cópia.", "The source and the destination are the same path. Use Copy with another name to create a copy."),
                        ));
                    }
                    protect_selected_source(&candidate)?;
                    // Only the first selected root may merge an existing target; duplicate basenames
                    // from other roots get unique targets so all selected content is preserved.
                    if conflict_mode == CopyConflictMode::Replace && reserved.insert(name_key(&candidate)) {
                        Some(candidate)
                    } else {
                        Some(unique_path(&candidate, is_dir, &mut reserved))
                    }
                } else {
                    None
                };

                if is_dir {
                    let mut absent = false;
                    if let Some(ref t) = target {
                        protect_selected_source(t)?;
                        validate_destination_path(t, true)?;
                        absent = matches!(fs::symlink_metadata(t), Err(e) if e.kind() == io::ErrorKind::NotFound);
                    }
                    pending.fetch_add(1, Ordering::AcqRel);
                    let _ = tx.send(Some((source.clone(), target, absent)));
                } else {
                    if !meta.is_file() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!("Arquivo especial (FIFO/socket/dispositivo) ignorado.", "Special file (FIFO/socket/device) skipped."),
                        ));
                    }
                    let record = build_planned_file(
                        source.clone(),
                        target,
                        file_snapshot_with_id(source, &meta),
                        conflict_mode,
                        &roots,
                        DestParent::Unchecked,
                    )?;
                    metrics.found_file(record.snapshot.len, &source.to_string_lossy());
                    planned_files.lock().unwrap().push(record);
                }
                Ok(())
            })();

            if let Err(err) = result {
                record_error(source, &err);
            }
        }

        if pending.load(Ordering::Acquire) == 0 {
            done.store(true, Ordering::Release);
            drop(tx);
        } else {
            let mut handles = Vec::with_capacity(scanners);
            for idx in 0..scanners {
                let tx = tx.clone();
                let rx = rx.clone();
                let pending = Arc::clone(&pending);
                let done = Arc::clone(&done);
                let cancel = cancel.clone();
                let metrics = Arc::clone(metrics);
                let planned_files = Arc::clone(&planned_files);
                let planned_dirs = Arc::clone(&planned_dirs);
                let roots_arc = Arc::clone(&roots_arc);
                let record_error = record_error.clone();

                if let Ok(h) = thread::Builder::new()
                    .name(format!("gt-scanner-{idx}"))
                    .spawn(move || {
                        // Manifesto local por thread: sem disputa de Mutex a cada arquivo encontrado.
                        let mut local_files: Vec<PlannedFile> = Vec::with_capacity(1024);
                        let mut local_dirs: Vec<PlannedDirectory> = Vec::with_capacity(128);
                        while !cancel.is_cancelled() && !done.load(Ordering::Acquire) {
                            let (src_dir, tgt_dir, tgt_absent) = match rx.recv_timeout(Duration::from_millis(25)) {
                                Ok(Some(job)) => job,
                                Ok(None) => break,
                                Err(RecvTimeoutError::Timeout) => continue,
                                Err(RecvTimeoutError::Disconnected) => break,
                            };

                            struct PendingGuard {
                                pending: Arc<AtomicUsize>,
                                done: Arc<AtomicBool>,
                                tx: crossbeam_channel::Sender<Option<ScanJob>>,
                                wake_count: usize,
                            }
                            impl Drop for PendingGuard {
                                fn drop(&mut self) {
                                    if self.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
                                        self.done.store(true, Ordering::Release);
                                        for _ in 0..self.wake_count {
                                            let _ = self.tx.send(None);
                                        }
                                    }
                                }
                            }
                            let _guard = PendingGuard {
                                pending: Arc::clone(&pending),
                                done: Arc::clone(&done),
                                tx: tx.clone(),
                                wake_count: scanners,
                            };

                            if cancel.is_cancelled() {
                                break;
                            }

                            let dir_meta = match fs::symlink_metadata(&src_dir) {
                                Ok(m) => m,
                                Err(err) => {
                                    record_error(&src_dir, &err);
                                    continue;
                                }
                            };
                            if let Err(err) = reject_symlink(&dir_meta) {
                                record_error(&src_dir, &err);
                                continue;
                            }

                            // O motor não percorre links. Um pacote .app copiado ou excluído
                            // em partes poderia perder frameworks ou invalidar a assinatura.
                            if crate::core::paths::is_application_bundle(&src_dir) {
                                record_error(&src_dir, &io::Error::new(
                                    io::ErrorKind::Unsupported,
                                    t!("Use o Finder para copiar ou excluir um aplicativo completo.", "Use Finder to copy or delete an entire application."),
                                ));
                                continue;
                            }
                            local_dirs.push(PlannedDirectory {
                                source: src_dir.clone(),
                                target: tgt_dir.clone(),
                                mode: file_mode(&dir_meta),
                            });
                            metrics.found_directory(&src_dir.to_string_lossy());

                            // Cada sistema lista a pasta do seu jeito e já entrega tipo e retrato dos itens.
                            let listed = scan_dir(&src_dir, &mut |entry_res| {
                                if cancel.is_cancelled() {
                                    return false;
                                }
                                let entry = match entry_res {
                                    Ok(e) => e,
                                    Err(err) => {
                                        record_error(&src_dir, &err);
                                        return true;
                                    }
                                };
                                let entry_path = src_dir.join(&entry.name);
                                let entry_res: io::Result<()> = (|| {
                                    let (kind, snapshot) = entry.info?;
                                    if kind == EntryKind::Link {
                                        return Err(link_error());
                                    }
                                    let entry_target = tgt_dir.as_ref().map(|t| t.join(&entry.name));

                                    if kind == EntryKind::Directory {
                                        #[cfg(target_os = "macos")]
                                        if volume_id(&src_dir, &dir_meta) != Some(snapshot.dev) {
                                            return Err(io::Error::new(
                                                io::ErrorKind::InvalidInput,
                                                t!("Unidade montada dentro da pasta. Seu conteúdo foi preservado.", "Mounted volume inside this folder. Its contents were preserved."),
                                            ));
                                        }
                                        // Pasta de destino que não existia: nada abaixo dela existe, e
                                        // as conferências do destino ficam para a criação e a cópia.
                                        let mut absent = tgt_absent;
                                        if let Some(ref t) = entry_target {
                                            if conflict_mode == CopyConflictMode::Replace
                                                && roots_arc.iter().any(|s| is_same_or_child(t, s))
                                            {
                                                return Err(io::Error::new(
                                                    io::ErrorKind::InvalidInput,
                                                    t!("O destino coincide com uma origem selecionada ou está dentro dela. A origem foi preservada; use Copiar com outro nome.", "The destination matches a selected source or is inside it. The source was preserved; use Copy with another name."),
                                                ));
                                            }
                                            if !absent {
                                                // A pasta-mãe foi conferida inteira ao entrar na fila.
                                                absent = probe_destination_leaf(t, true)?.is_none();
                                            }
                                        }
                                        pending.fetch_add(1, Ordering::AcqRel);
                                        if tx.send(Some((entry_path.clone(), entry_target, absent))).is_err() {
                                            pending.fetch_sub(1, Ordering::AcqRel);
                                        }
                                    } else if kind == EntryKind::File {
                                        let record = build_planned_file(
                                            entry_path.clone(),
                                            entry_target,
                                            snapshot,
                                            conflict_mode,
                                            &roots_arc,
                                            if tgt_absent { DestParent::Absent } else { DestParent::Checked },
                                        )?;
                                        metrics.found_file(
                                            record.snapshot.len,
                                            &entry_path.to_string_lossy(),
                                        );
                                        local_files.push(record);
                                    } else {
                                        return Err(io::Error::new(
                                            io::ErrorKind::InvalidInput,
                                            t!("Arquivo especial (FIFO/socket/dispositivo) ignorado.", "Special file (FIFO/socket/device) skipped."),
                                        ));
                                    }
                                    Ok(())
                                })();

                                if let Err(err) = entry_res {
                                    record_error(&entry_path, &err);
                                }
                                true
                            });
                            if let Err(err) = listed {
                                record_error(&src_dir, &err);
                            }
                        }
                        if !local_files.is_empty() {
                            planned_files.lock().unwrap().append(&mut local_files);
                        }
                        if !local_dirs.is_empty() {
                            planned_dirs.lock().unwrap().append(&mut local_dirs);
                        }
                    })
                {
                    handles.push(h);
                }
            }
            drop(tx);
            let mut failed = handles.is_empty();
            for h in handles {
                failed |= h.join().is_err();
            }
            if failed || (!cancel.is_cancelled() && pending.load(Ordering::Acquire) != 0) {
                return Err(io::Error::other(t!("Inventário incompleto", "Incomplete inventory")));
            }
        }

        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        let files = std::mem::take(&mut *planned_files.lock().unwrap());
        let directories = std::mem::take(&mut *planned_dirs.lock().unwrap());
        Ok(OperationPlan { files, directories, roots })
    }

    fn copy_plan<E>(
        plan: &mut OperationPlan,
        workers: usize,
        metrics: &Arc<OperationMetrics>,
        record_error: &E,
        cancel: &CancelToken,
    ) where
        E: Fn(&Path, &io::Error) + Send + Sync + Clone + 'static,
    {
        if plan.files.is_empty() {
            return;
        }
        // Escalonamento LPT só para os GRANDES (≥ 16 MiB): começam primeiro, eliminando a "cauda" em
        // que um arquivo gigante prende o fim da cópia. Os pequenos são intercalados por pasta
        // (`interleave_by_parent`) para as threads não disputarem a trava da mesma pasta.
        const LARGE: u64 = 16 << 20;
        // Os grandes saem da lista sem copiar o resto (a ordem dos pequenos fica a mesma).
        let mut large: Vec<PlannedFile> = plan.files.extract_if(.., |f| f.snapshot.len >= LARGE).collect();
        large.sort_by_key(|f| std::cmp::Reverse(f.snapshot.len));
        let first_dest = plan.files.first().or_else(|| large.first()).and_then(|f| {
            let dir = f.target.as_deref()?.parent()?;
            Some((fs::metadata(dir).ok()?, dir, f.snapshot.dev))
        });
        let btrfs_dest = first_dest.as_ref().is_some_and(|(_, dir, _)| is_btrfs(dir));
        // btrfs: localidade por pasta e no máximo 8 workers (medido: 32 workers = 60% mais lento).
        // Origem no mesmo volume: a cópia é só referência (reflink), tudo metadado, e aí 4 rende
        // mais (medido em 123 mil arquivos: 1,14 s com 4, 1,28 s com 8, 1,37 s com 2).
        let same_volume = first_dest
            .as_ref()
            .is_some_and(|(meta, dir, src_dev)| file_snapshot_from_metadata(dir, meta).dev == *src_dev);
        let workers = match (btrfs_dest, same_volume) {
            (true, true) => workers.min(4),
            (true, false) => workers.min(8),
            _ => workers,
        };
        if !btrfs_dest {
            plan.files = interleave_by_parent(std::mem::take(&mut plan.files));
        }
        if !large.is_empty() {
            plan.files.splice(0..0, large);
        }

        #[cfg(target_os = "linux")]
        let preferred = (btrfs_dest && same_volume && workers > 1 && plan.files.len() >= 4096)
            .then(crate::platform::linux::copy_affinity::performance_cpus)
            .flatten();

        // Um arquivo por vez: com a ordem por pasta, cada thread ainda pega arquivos vizinhos da mesma
        // pasta (medido: lotes de 16 ou 64 não mudaram o tempo).
        for_each_batched(
            &plan.files,
            workers,
            1,
            cancel,
            "gt-copy",
            || {
                #[cfg(target_os = "linux")]
                {
                    let affinity = preferred.as_deref().and_then(|cpus| {
                        crate::platform::linux::copy_affinity::prefer(cpus, workers)
                    });
                    let mut copier = NativeCopier::new();
                    copier.parallel_ranges = plan.files.len() == 1 && workers > 1;
                    (copier, affinity)
                }
                #[cfg(not(target_os = "linux"))]
                (NativeCopier::new(), ())
            },
            |(copier, _affinity), file| {
                metrics.current(&file.source.to_string_lossy());
                let mut written: u64 = 0;
                let copy_res = copy_planned_file(file, copier, cancel, &mut |delta| {
                    written += delta;
                    metrics.written(delta);
                    Ok(())
                });
                match copy_res {
                    Ok(()) => metrics.complete_file(file.snapshot.len, false),
                    Err(_) if cancel.is_cancelled() => {
                        if written > 0 {
                            metrics.abandon(written);
                        }
                    }
                    Err(err) => {
                        if written > 0 {
                            metrics.abandon(written);
                        }
                        record_error(&file.source, &err);
                    }
                }
            },
        );
    }

    fn delete_plan<E>(
        plan: &mut OperationPlan,
        workers: usize,
        metrics: &Arc<OperationMetrics>,
        record_error: &E,
        cancel: &CancelToken,
    ) where
        E: Fn(&Path, &io::Error) + Send + Sync + Clone + 'static,
    {
        let btrfs_src = plan
            .files
            .first()
            .map(|f| f.source.as_path())
            .or_else(|| plan.directories.first().map(|d| d.source.as_path()))
            .and_then(|p| p.parent())
            .is_some_and(is_btrfs);
        // Btrfs (Samsung 9100 PRO): cada remoção é uma transação na árvore de metadados, e mais
        // threads só disputam as mesmas travas.
        // Medido em 123 mil arquivos: 0,80 s com 2, 0,83 s com 3, 0,89 s com 4, 1,06 s com 8.
        let workers = if btrfs_src { workers.min(2) } else { workers };
        // Unidades de trabalho de uma pasta só (a varredura já entrega os arquivos de cada pasta
        // juntos), em pedaços de até 256: cada thread apaga numa pasta diferente, sem disputar a
        // trava da mesma pasta. Ordenadas pelo número do pedaço: as primeiras partes de todas as
        // pastas antes das segundas, então duas threads só se encontram numa pasta enorme no fim.
        let files = std::mem::take(&mut plan.files);
        let mut units: Vec<(usize, &[PlannedFile])> = files
            .chunk_by(|a, b| a.source.parent() == b.source.parent())
            .flat_map(|run| run.chunks(256).enumerate())
            .collect();
        units.sort_by_key(|u| u.0);
        let roots = &plan.roots;
        for_each_batched(&units, workers, 1, cancel, "gt-del-file", || (), |_, (_, unit)| {
            delete_unit(unit, roots, cancel, &mut |file, res| match res {
                Ok(()) => {
                    metrics.complete_deleted_file(file.snapshot.len, &file.source.to_string_lossy())
                }
                Err(err) => record_error(&file.source, &err),
            });
        });

        if cancel.is_cancelled() {
            return;
        }

        // Barreira de profundidade de baixo para cima: filhos sempre antes dos pais.
        // Nunca remove recursivamente entradas não inventariadas (`fs::remove_dir` só remove pastas vazias).
        let mut by_depth: BTreeMap<usize, Vec<&Path>> = BTreeMap::new();
        for dir in &plan.directories {
            by_depth
                .entry(dir.source.components().count())
                .or_default()
                .push(dir.source.as_path());
        }
        for (_depth, dirs) in by_depth.into_iter().rev() {
            if cancel.is_cancelled() {
                return;
            }
            for_each_batched(&dirs, workers, 16, cancel, "gt-del-dir", || (), |_, dir| {
                let res = fs::symlink_metadata(dir).and_then(|m| {
                    reject_symlink(&m)?;
                    fs::remove_dir(dir)
                });
                match res {
                    Ok(()) => metrics.complete_directory(),
                    Err(err) => record_error(dir, &err),
                }
            });
        }
    }
}

pub fn copy_planned_file<F>(
    file: &PlannedFile,
    copier: &mut NativeCopier,
    cancel: &CancelToken,
    on_written: &mut F,
) -> io::Result<()>
where
    F: FnMut(u64) -> Result<(), io::Error>,
{
    let target = file.target.as_ref().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, t!("Destino ausente para cópia.", "Missing destination for the copy."))
    })?;
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, t!("Pasta de destino inválida.", "Invalid destination folder."))
    })?;
    if file.existing_target.is_none() && copy_planned_file_unnamed(file, target, parent, copier, cancel, on_written)? {
        return Ok(());
    }
    let temp = parent.join(format!(".gt-{}.tmp", Uuid::new_v4().simple()));
    let mut temp_created = false;
    let mut published = false;

    let result: io::Result<()> = (|| {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        validate_source_path(&file.source, &file.snapshot)?;
        if same_path(&file.source, target) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("A origem e o destino do arquivo são o mesmo caminho.", "The source and the destination of the file are the same path."),
            ));
        }
        validate_destination_path(target, false)?;
        if file.conflict_mode == CopyConflictMode::Replace {
            validate_destination_file(file)?;
        }

        // Open source with guarded handle so file stays pinned and verified.
        let mut src_file = open_source_guarded(&file.source, &file.snapshot)?;
        validate_open_source(&file.source, &src_file, &file.snapshot)?;

        // Marcado antes: uma cópia que falha no meio ou é cancelada não deixa o temporário para trás.
        temp_created = true;
        copier.copy_to_new_file(&mut src_file, &file.snapshot, &temp, cancel, on_written)?;

        validate_open_source(&file.source, &src_file, &file.snapshot)?;
        drop(src_file);

        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        validate_destination_path(target, false)?;
        if file.conflict_mode == CopyConflictMode::Replace {
            validate_destination_file(file)?;
            if file.existing_target.is_some() {
                atomic_replace(&temp, target)?;
            } else {
                rename_noreplace(&temp, target)?;
            }
        } else {
            rename_noreplace(&temp, target)?;
        }
        published = true;
        Ok(())
    })();

    // Defensive cleanup: never mask the primary error or cancellation if cleanup fails!
    if !published
        && temp_created
        && let Ok(meta) = fs::symlink_metadata(&temp)
        && !is_link_or_reparse(&meta)
    {
        set_owner_rw_permissions(&temp);
        let _ = fs::remove_file(&temp);
    }

    result
}

/// Cria uma pasta de destino cuja mãe já existe (a criação vai nível por nível). A mãe é aberta
/// com recusa de link em qualquer componente e a pasta nasce dentro dela: um link trocado no
/// caminho no meio da operação não leva a criação para outro lugar.
fn create_destination_dir(target: &Path) -> io::Result<()> {
    if let (Some(parent), Some(name)) = (target.parent(), target.file_name()) {
        match open_dir_no_symlinks(&normalize_lexical(parent)) {
            Ok(Some(dir)) => {
                return match make_dir_at(&dir, name) {
                    Ok(()) => Ok(()),
                    // Já existe: vale se for uma pasta de verdade (mesclagem); senão, a mensagem de sempre.
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => validate_destination_path(target, true),
                    Err(err) => Err(err),
                };
            }
            Ok(None) => {}
            Err(err) => return Err(validate_destination_path(target, true).err().unwrap_or(err)),
        }
    }
    validate_destination_path(target, true)
        .and_then(|_| fs::create_dir_all(target))
        .and_then(|_| validate_destination_path(target, true))
}

/// Caminho rápido da cópia quando não há arquivo a substituir. As garantias são as do caminho
/// comum, cobradas pelo sistema: a pasta de destino é aberta com recusa de link em qualquer
/// componente (no lugar de uma consulta por componente, duas vezes por arquivo) e o arquivo só
/// aparece com o nome final quando está pronto, sem nunca substituir outro. Cada sistema faz isso
/// do seu jeito, em `platform::copier`.
/// `Ok(false)`: sem suporte aqui (sistema ou sistema de arquivos); nada foi feito.
fn copy_planned_file_unnamed<F>(
    file: &PlannedFile,
    target: &Path,
    parent: &Path,
    copier: &mut NativeCopier,
    cancel: &CancelToken,
    on_written: &mut F,
) -> io::Result<bool>
where
    F: FnMut(u64) -> Result<(), io::Error>,
{
    let Some(name) = target.file_name() else {
        return Ok(false);
    };
    if !copier.tmpfile_enabled() {
        return Ok(false);
    }
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    // A pasta do arquivo anterior, se for a mesma, já está aberta (e foi aberta sem seguir link).
    let dir = match copier.take_dest_dir(parent) {
        Some(dir) => dir,
        None => match open_dir_no_symlinks(&normalize_lexical(parent)) {
            Ok(Some(dir)) => dir,
            Ok(None) => return Ok(false),
            // Link no caminho ou arquivo onde devia haver pasta: a conferência por componente dá a
            // mensagem certa.
            Err(err) => return Err(validate_destination_path(target, false).err().unwrap_or(err)),
        },
    };
    // Sem `lstat` antes: abrir sem seguir link e conferir o descritor (tipo, tamanho, data) cobre o mesmo.
    let mut src_file = open_source_guarded(&file.source, &file.snapshot)?;
    validate_open_source(&file.source, &src_file, &file.snapshot)?;
    // O nome já em uso aparece ao criar (Windows) ou ao publicar (Linux), sempre sem tocar em nada.
    let name_taken = |err: io::Error| {
        if err.kind() != io::ErrorKind::AlreadyExists {
            return err;
        }
        // Já existe algo com o nome: as conferências de sempre dizem o quê (a própria origem, pasta,
        // link, arquivo novo). Nada foi tocado, então conferir só agora não muda o resultado.
        if same_path(&file.source, target) {
            return io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("A origem e o destino do arquivo são o mesmo caminho.", "The source and the destination of the file are the same path."),
            );
        }
        let mut detail = validate_destination_path(target, false);
        if detail.is_ok() && file.conflict_mode == CopyConflictMode::Replace {
            detail = validate_destination_file(file);
        }
        detail.err().unwrap_or(err)
    };
    let Some(unnamed) = copier
        .copy_to_tmpfile(&mut src_file, &file.snapshot, &dir, name, cancel, on_written)
        .map_err(name_taken)?
    else {
        return Ok(false);
    };
    validate_open_source(&file.source, &src_file, &file.snapshot)?;
    drop(src_file);
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    publish_tmpfile(&unnamed, &dir, name).map_err(name_taken)?;
    copier.keep_dest_dir(parent, dir);
    Ok(true)
}

/// Apaga os arquivos de uma unidade (todos da mesma pasta). A pasta é aberta uma vez, por baixo
/// da seleção e sem seguir link, e cada arquivo é conferido e apagado por nome dentro dela, sem
/// percorrer o caminho inteiro duas vezes por arquivo.
fn delete_unit(
    unit: &[PlannedFile],
    roots: &[PathBuf],
    cancel: &CancelToken,
    done: &mut dyn FnMut(&PlannedFile, io::Result<()>),
) {
    if let Some(parent) = unit.first().and_then(|f| f.source.parent()) {
        match open_dir_beneath(parent, roots) {
            Ok(Some(dir)) => {
                for file in unit {
                    if cancel.is_cancelled() {
                        return;
                    }
                    done(file, delete_planned_file_at(&dir, file));
                }
                return;
            }
            Ok(None) => {}
            Err(err) => {
                // Pasta trocada por link ou sumiu: nenhum arquivo dela é tocado.
                for file in unit {
                    done(file, Err(io::Error::new(err.kind(), err.to_string())));
                }
                return;
            }
        }
    }
    for file in unit {
        if cancel.is_cancelled() {
            return;
        }
        done(file, delete_planned_file(file));
    }
}

fn delete_planned_file_at(dir: &fs::File, file: &PlannedFile) -> io::Result<()> {
    let name = file.source.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, t!("Nome de origem inválido.", "Invalid source name.")))?;
    remove_file_at_checked(dir, name, &file.snapshot)
}

fn delete_planned_file(file: &PlannedFile) -> io::Result<()> {
    let meta = fs::symlink_metadata(&file.source)?;
    reject_symlink(&meta)?;
    let current = file_snapshot_from_metadata(&file.source, &meta);
    if !current.matches_content(&file.snapshot) {
        return Err(io::Error::other(
            t!("Arquivo alterado depois da varredura. Atualize a lista e tente novamente.", "File changed after the scan. Refresh the list and try again."),
        ));
    }
    if current.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!("O arquivo é somente leitura e foi preservado.", "The file is read-only and was preserved."),
        ));
    }
    fs::remove_file(&file.source)
}

/// O que já se sabe da pasta de destino de um arquivo na varredura.
#[derive(Clone, Copy)]
enum DestParent {
    /// Nada: confere o caminho inteiro.
    Unchecked,
    /// A pasta existe e foi conferida inteira: basta olhar o próprio arquivo.
    Checked,
    /// A pasta não existia: o arquivo também não; a criação e a cópia conferem de novo.
    Absent,
}

/// Pasta de destino na fila da varredura: origem, destino e "o destino não existia".
type ScanJob = (PathBuf, Option<PathBuf>, bool);

fn build_planned_file(
    source: PathBuf,
    target: Option<PathBuf>,
    snapshot: FileSnapshot,
    conflict_mode: CopyConflictMode,
    roots: &[PathBuf],
    parent: DestParent,
) -> io::Result<PlannedFile> {
    let mut existing_target = None;
    if let Some(ref t) = target {
        let same_path_error = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("A origem e o destino do arquivo são o mesmo caminho.", "The source and the destination of the file are the same path."),
            )
        };
        if conflict_mode == CopyConflictMode::Replace
            && roots.iter().any(|root| is_same_or_child(t, root))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("O destino coincide com uma origem selecionada ou está dentro dela. A origem foi preservada; use Copiar com outro nome.", "The destination matches a selected source or is inside it. The source was preserved; use Copy with another name."),
            ));
        }
        match parent {
            DestParent::Absent => {}
            DestParent::Checked => {
                // Uma consulta só: o mesmo inode é a própria origem; senão vale como o destino existente.
                if let Some(m) = probe_destination_leaf(t, false)? {
                    let current = file_snapshot_from_metadata(t, &m);
                    // (0, 0): sistema sem número de inode (Windows sem o id do arquivo); aí não decide.
                    if current.dev == snapshot.dev && current.ino == snapshot.ino && (current.dev, current.ino) != (0, 0) {
                        return Err(same_path_error());
                    }
                    if conflict_mode == CopyConflictMode::Replace {
                        // Com o identificador: é ele que reconhece, na hora de substituir, um
                        // destino trocado por outro de mesmo tamanho e data.
                        existing_target = Some(existing_destination_snapshot(file_snapshot_with_id(t, &m))?);
                    }
                }
            }
            DestParent::Unchecked => {
                if same_path(&source, t) {
                    return Err(same_path_error());
                }
                validate_destination_path(t, false)?;
                if conflict_mode == CopyConflictMode::Replace {
                    existing_target = capture_destination_file(t)?;
                }
            }
        }
    }
    Ok(PlannedFile {
        source,
        target,
        snapshot,
        conflict_mode,
        existing_target,
    })
}

fn validate_source_path(path: &Path, expected: &FileSnapshot) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    reject_symlink(&meta)?;
    let current = file_snapshot_from_metadata(path, &meta);
    if !current.matches_content(expected) {
        return Err(io::Error::other(
            t!("Arquivo alterado depois da varredura. Atualize a lista e tente novamente.", "File changed after the scan. Refresh the list and try again."),
        ));
    }
    Ok(())
}

fn validate_open_source(path: &Path, file: &fs::File, expected: &FileSnapshot) -> io::Result<()> {
    let meta = file.metadata()?;
    if meta.is_dir() {
        return Err(io::Error::other(
            t!("Arquivo alterado depois da varredura. Atualize a lista e tente novamente.", "File changed after the scan. Refresh the list and try again."),
        ));
    }
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Arquivo especial (FIFO/socket/dispositivo) ignorado.", "Special file (FIFO/socket/device) skipped."),
        ));
    }
    let current = file_snapshot_from_metadata(path, &meta);
    if !current.matches_content(expected) {
        return Err(io::Error::other(
            t!("Arquivo alterado depois da varredura. Atualize a lista e tente novamente.", "File changed after the scan. Refresh the list and try again."),
        ));
    }
    Ok(())
}

pub fn capture_destination_file(path: &Path) -> io::Result<Option<FileSnapshot>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    reject_symlink(&meta)?;
    if meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("O destino existente é uma pasta, mas a origem é um arquivo.", "The existing destination is a folder, but the source is a file."),
        ));
    }
    existing_destination_snapshot(file_snapshot_with_id(path, &meta)).map(Some)
}

fn existing_destination_snapshot(snap: FileSnapshot) -> io::Result<FileSnapshot> {
    if snap.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!("O arquivo de destino é somente leitura e foi preservado.", "The destination file is read-only and was preserved."),
        ));
    }
    Ok(snap)
}

fn validate_destination_file(file: &PlannedFile) -> io::Result<()> {
    let target = file.target.as_ref().unwrap();
    let current = capture_destination_file(target)?;
    // O mesmo arquivo do inventário: identidade, conteúdo e permissão. A data de acesso fica de
    // fora, porque uma simples leitura por outro programa a muda.
    let unchanged = match (&file.existing_target, &current) {
        (None, None) => true,
        (Some(old), Some(new)) => {
            (old.dev, old.ino, old.mode) == (new.dev, new.ino, new.mode) && old.matches_content(new)
        }
        _ => false,
    };
    if !unchanged {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            if file.existing_target.is_none() {
                t!("Um arquivo apareceu no destino após o inventário e foi preservado. Atualize a lista e tente novamente.", "A file appeared at the destination after the inventory and was preserved. Refresh the list and try again.")
            } else {
                t!("O arquivo de destino foi alterado ou removido após o inventário e foi preservado. Atualize a lista e tente novamente.", "The destination file was changed or removed after the inventory and was preserved. Refresh the list and try again.")
            },
        ));
    }
    Ok(())
}

/// Validates every existing path component from `/` down to `path` to block symlink traversal
/// and file-vs-directory type collisions.
pub fn validate_destination_path(path: &Path, expect_directory: bool) -> io::Result<()> {
    let full = normalize_lexical(path);
    // `ancestors` para na raiz ("/", "C:\\", "\\\\srv\\share"), como `is_filesystem_root`.
    let mut chain: Vec<&Path> = full.ancestors().collect();
    chain.reverse();

    for (idx, component) in chain.iter().enumerate() {
        let meta = match fs::symlink_metadata(component) {
            Ok(m) => m,
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) => return Err(err),
        };
        reject_symlink(&meta)?;
        let is_last = idx + 1 == chain.len();
        let expected_dir = expect_directory || !is_last;
        let actual_dir = meta.is_dir();
        if actual_dir != expected_dir {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                if expected_dir {
                    t!("Uma pasta de destino coincide com um arquivo existente; o item foi preservado.", "A destination folder matches an existing file; the item was preserved.")
                } else {
                    t!("Um arquivo de destino coincide com uma pasta existente; a pasta foi preservada.", "A destination file matches an existing folder; the folder was preserved.")
                },
            ));
        }
    }
    Ok(())
}

/// Só o último componente, para um item cuja pasta-mãe já passou por `validate_destination_path`:
/// na varredura isso troca um `lstat` por componente do caminho por um único. `None`: não existe.
fn probe_destination_leaf(path: &Path, expect_directory: bool) -> io::Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    reject_symlink(&meta)?;
    if meta.is_dir() != expect_directory {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            if expect_directory {
                t!("Uma pasta de destino coincide com um arquivo existente; o item foi preservado.", "A destination folder matches an existing file; the item was preserved.")
            } else {
                t!("Um arquivo de destino coincide com uma pasta existente; a pasta foi preservada.", "A destination file matches an existing folder; the folder was preserved.")
            },
        ));
    }
    Ok(Some(meta))
}

fn link_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."),
    )
}

fn reject_symlink(meta: &fs::Metadata) -> io::Result<()> {
    if is_link_or_reparse(meta) {
        return Err(link_error());
    }
    Ok(())
}
