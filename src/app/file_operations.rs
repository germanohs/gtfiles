use crate::core::file_snapshot::EntryKind;
pub use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};
use crate::core::paths::{RootSet, indexed_roots, validate_operation_paths};
pub use crate::core::paths::{
    detect_paste_conflicts, is_filesystem_root, is_same_or_child, normalize_lexical,
    normalize_roots, unique_path,
};
use crate::core::settings::OperationProfile;
#[cfg(not(target_os = "macos"))]
pub use crate::platform::elevation::{build_root_copy_args, build_root_delete_args};
pub use crate::platform::elevation::{
    elevation_label, run_root_copy, run_root_delete, run_root_move,
};
pub use crate::platform::fs_ops::{is_btrfs, safe_rename, same_path};
use crate::platform::paths::name_key;

use crate::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationProgress, OperationReporter,
    OperationResult, ProgressCallback,
};
use crate::platform::copier::{
    NativeCopier, cancelled_error, make_dir_at, open_dir_beneath, open_dir_no_symlinks,
    open_source_guarded, publish_tmpfile, remove_file_at_checked, rename_noreplace,
};
use crate::platform::fs_ops::{
    atomic_replace, check_exact_path, file_mode, file_snapshot_from_metadata,
    file_snapshot_with_id, is_link_or_reparse, scan_dir, set_owner_rw_permissions, volume_id,
};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

use crate::core::parallel::{IoJob, for_each_batched, walk_jobs};

/// Intercala os arquivos de pastas diferentes (round-robin por pasta-pai, mantendo a ordem dentro
/// de cada pasta). Criar/renomear/apagar arquivos na MESMA pasta é serializado pelo kernel
/// (trava `i_rwsem` do diretório, ext4/btrfs/XFS); com as pastas intercaladas, as N threads
/// trabalham em pastas diferentes ao mesmo tempo. Medido: 2× mais rápido em 40 mil arquivos pequenos.
fn interleave_by_parent(files: Vec<PlannedFile>) -> Vec<PlannedFile> {
    use std::collections::HashMap;
    if files.len() < 2
        || files
            .iter()
            .all(|f| f.source.parent() == files[0].source.parent())
    {
        return files;
    }
    let total = files.len();
    let mut slots: HashMap<PathBuf, usize> = HashMap::new();
    let mut groups: Vec<std::collections::VecDeque<PlannedFile>> = Vec::new();
    for file in files {
        let parent = file.source.parent().unwrap_or_else(|| Path::new(""));
        let slot = slots.get(parent).copied().unwrap_or_else(|| {
            groups.push(std::collections::VecDeque::new());
            slots.insert(parent.to_owned(), groups.len() - 1);
            groups.len() - 1
        });
        groups[slot].push_back(file);
    }
    // Descartar os grupos vazios mantém o custo linear mesmo com pastas muito desiguais.
    let mut out = Vec::with_capacity(total);
    while !groups.is_empty() {
        groups.retain_mut(|group| {
            out.push(group.pop_front().unwrap());
            !group.is_empty()
        });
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

#[derive(Default)]
struct OperationPlan {
    files: Vec<PlannedFile>,
    directories: Vec<PlannedDirectory>,
    /// The selected items, normalized (the delete opens folders beneath them).
    roots: Vec<PathBuf>,
}

impl OperationPlan {
    fn directory_levels(&self, destination: bool) -> BTreeMap<usize, Vec<&Path>> {
        let mut levels = BTreeMap::<_, Vec<_>>::new();
        for dir in &self.directories {
            let path = if destination {
                dir.target.as_deref()
            } else {
                Some(dir.source.as_path())
            };
            if let Some(path) = path {
                levels
                    .entry(path.components().count())
                    .or_default()
                    .push(path);
            }
        }
        levels
    }
}

/// Progresso e amostras de erro de uma etapa, compartilhados pelos leitores e executores.
struct OperationLog {
    metrics: Arc<OperationMetrics>,
    reporter: OperationReporter,
    errors: Mutex<Vec<String>>,
}

impl OperationLog {
    fn start(callback: Option<ProgressCallback>, interval: u64) -> Self {
        let metrics = Arc::new(OperationMetrics::new());
        let reporter = OperationReporter::start(Arc::clone(&metrics), callback, interval);
        Self {
            metrics,
            reporter,
            errors: Mutex::default(),
        }
    }

    fn record_error(&self, path: &Path, err: &io::Error) {
        self.metrics.error();
        let mut errors = self.errors.lock().unwrap();
        if errors.len() < MAX_ERROR_MESSAGES {
            errors.push(format!("{}: {err}", path.display()));
        }
    }

    fn phase(&self, phase: OperationPhase) {
        self.metrics.set_phase(phase);
        self.reporter.publish();
    }

    fn reject(mut self, error: &str, cancel: &CancelToken) -> OperationResult {
        self.metrics.error();
        self.errors.get_mut().unwrap().push(error.to_owned());
        self.finish(cancel)
    }

    fn finish(mut self, cancel: &CancelToken) -> OperationResult {
        self.reporter.stop();
        let cancelled = cancel.is_cancelled();
        self.metrics.set_phase(if cancelled {
            OperationPhase::Cancelled
        } else {
            OperationPhase::Completed
        });
        let final_progress = self.reporter.publish();
        OperationResult {
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled,
            errors: self.errors.into_inner().unwrap(),
            final_progress,
        }
    }
}

/// Inventário completo antes da primeira escrita ou exclusão. Os arquivos
/// só aparecem completos e as pastas vazias são removidas de baixo para cima.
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
            Some(destination),
            OperationProfile {
                scanners,
                workers,
                refresh_interval_seconds,
            },
            &cancel,
            conflict_mode,
            cb,
            HashSet::new(),
        )
        .0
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
            OperationProfile {
                scanners,
                workers,
                refresh_interval_seconds,
            },
            &cancel,
            CopyConflictMode::Rename,
            cb,
            HashSet::new(),
        )
        .0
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
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        if let Err(error) = validate_operation_paths(paths, Some(destination)) {
            return OperationLog::start(cb, refresh_interval_seconds).reject(error, &cancel);
        }
        let dest = normalize_lexical(destination);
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
                errors.push(tf!(
                    "{}: o destino não é uma pasta.",
                    "{}: the destination is not a folder.",
                    dest.display()
                ));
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
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "Não é permitido mover a raiz de uma unidade.",
                                "Moving the root of a drive is not allowed."
                            ),
                        ));
                    }
                    check_exact_path(&src)?;
                    check_exact_path(&dest)?;
                    let meta = fs::symlink_metadata(&src)?;
                    if meta.is_dir() && is_same_or_child(&dest, &src) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "O destino não pode ser a própria origem nem uma subpasta dela.",
                                "The destination cannot be the source itself or one of its subfolders."
                            ),
                        ));
                    }
                    if src.parent() == Some(dest.as_path()) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "O item já está na pasta de destino.",
                                "The item is already in the destination folder."
                            ),
                        ));
                    }
                    let name = src.file_name().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!("Nome de origem inválido.", "Invalid source name."),
                        )
                    })?;
                    let mut target = dest.join(name);
                    let exists = fs::symlink_metadata(&target).is_ok()
                        || reserved.contains(&name_key(&target));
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
                    Ok(false) => slow.push(src),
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
            let (copy_res, plan) = Self::run(
                &slow,
                Some(&dest),
                OperationProfile {
                    scanners,
                    workers,
                    refresh_interval_seconds,
                },
                &cancel,
                conflict_mode,
                cb.clone(),
                moved,
            );
            cancelled = copy_res.cancelled;
            let copy_ok = copy_res.errors.is_empty()
                && copy_res.final_progress.errors == 0
                && !copy_res.cancelled;
            errors.extend(copy_res.errors);
            final_progress = copy_res.final_progress;
            final_progress.completed_files += renamed;
            final_progress.total_files += renamed;
            if copy_ok && let Some(plan) = plan {
                // Apaga só o que foi inventariado e copiado, conferindo cada arquivo com o inventário:
                // um arquivo criado ou alterado na origem durante a cópia fica (e a pasta dele também).
                let del_res = Self::delete_from_plan(
                    plan,
                    workers,
                    &cancel,
                    refresh_interval_seconds,
                    cb.clone(),
                );
                cancelled = del_res.cancelled;
                errors.extend(
                    del_res
                        .errors
                        .into_iter()
                        .map(|e| tf!("(origem não removida) {e}", "(source not removed) {e}")),
                );
                final_progress.errors += del_res.final_progress.errors;
            } else if !cancelled {
                errors.push(t!("A cópia teve ocorrências: as origens foram mantidas intactas (nada foi apagado).", "The copy had issues: the sources were kept intact (nothing was deleted).").to_string());
            }
        }

        final_progress.phase = if cancelled {
            OperationPhase::Cancelled
        } else {
            OperationPhase::Completed
        };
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

    /// A movimentação reutiliza o inventário da cópia. Os nomes ocupados por
    /// renomeações anteriores da mesma operação ficam reservados.
    fn run(
        paths: &[PathBuf],
        destination: Option<&Path>,
        profile: OperationProfile,
        cancel: &CancelToken,
        conflict_mode: CopyConflictMode,
        callback: Option<ProgressCallback>,
        taken: HashSet<PathBuf>,
    ) -> (OperationResult, Option<OperationPlan>) {
        let job = IoJob::start();
        let workers = job.budget(profile.workers);
        let log = OperationLog::start(callback, profile.refresh_interval_seconds);
        if let Err(error) = validate_operation_paths(paths, destination) {
            return (log.reject(error, cancel), None);
        }
        let destination = destination.map(normalize_lexical);
        let mut plan = None;
        if !cancel.is_cancelled() {
            plan = Self::scan(
                paths,
                destination.as_deref(),
                job.budget(profile.scanners),
                conflict_mode,
                taken,
                &log,
                cancel,
            );
        }

        // Nenhuma escrita, nem mesmo temporária, antes do fim do inventário.
        if let Some(plan) = &mut plan {
            log.phase(OperationPhase::Preparing);
            if !cancel.is_cancelled() {
                match destination {
                    Some(dest) => {
                        if let Err(err) = Self::execute_copy(plan, &dest, workers, &log, cancel) {
                            log.record_error(&dest, &err);
                        }
                    }
                    None => Self::delete_plan(plan, workers, &log, cancel),
                }
            }
        }
        (log.finish(cancel), plan)
    }

    fn execute_copy(
        plan: &mut OperationPlan,
        dest: &Path,
        workers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        if plan.files.is_empty() && plan.directories.is_empty() {
            return Ok(());
        }
        validate_destination_path(dest, true)?;
        fs::create_dir_all(dest)?;
        validate_destination_path(dest, true)?;
        // Os pais são criados antes dos filhos, em paralelo dentro do mesmo nível.
        for level in plan.directory_levels(true).into_values() {
            if cancel.is_cancelled() {
                break;
            }
            for_each_batched(
                &level,
                workers,
                16,
                cancel,
                "gt-mkdir",
                || (),
                |_, target| match create_destination_dir(target) {
                    Ok(()) => log.metrics.complete_directory(),
                    Err(err) => log.record_error(target, &err),
                },
            );
        }
        if !cancel.is_cancelled() {
            log.phase(OperationPhase::Copying);
            Self::copy_plan(plan, workers, log, cancel);
        }
        Ok(())
    }

    /// Exclusão a partir de um inventário já feito (a etapa final de mover entre discos).
    fn delete_from_plan(
        mut plan: OperationPlan,
        workers: usize,
        cancel: &CancelToken,
        refresh_interval_seconds: u64,
        callback: Option<ProgressCallback>,
    ) -> OperationResult {
        let job = IoJob::start();
        let log = OperationLog::start(callback, refresh_interval_seconds);
        // A cópia pode ter intercalado as pastas, a exclusão trabalha com cada pasta junta.
        plan.files
            .sort_by(|a, b| a.source.parent().cmp(&b.source.parent()));
        for f in &plan.files {
            log.metrics.found_file(f.snapshot.len, "");
        }
        for _ in &plan.directories {
            log.metrics.found_directory("");
        }
        if !cancel.is_cancelled() {
            Self::delete_plan(&mut plan, job.budget(workers), &log, cancel);
        }
        log.finish(cancel)
    }

    fn scan(
        paths: &[PathBuf],
        destination: Option<&Path>,
        scanners: usize,
        conflict_mode: CopyConflictMode,
        mut reserved: HashSet<PathBuf>,
        log: &OperationLog,
        cancel: &CancelToken,
    ) -> Option<OperationPlan> {
        let (roots, mut protected) = indexed_roots(paths);
        if conflict_mode != CopyConflictMode::Replace {
            protected = RootSet::default();
        }
        let mut plan = OperationPlan::default();
        let mut jobs = Vec::new();
        for source in &roots {
            if cancel.is_cancelled() {
                return None;
            }
            let result: io::Result<()> = (|| {
                if is_filesystem_root(source) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        t!(
                            "Selecione uma pasta dentro da unidade, não a raiz do sistema de arquivos.",
                            "Select a folder inside the drive, not the root of the file system."
                        ),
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
                            t!(
                                "O destino não pode ser a própria origem nem uma subpasta dela.",
                                "The destination cannot be the source itself or one of its subfolders."
                            ),
                        ));
                    }
                    let file_name = source.file_name().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!("Nome de origem inválido.", "Invalid source name."),
                        )
                    })?;
                    let candidate = dest.join(file_name);
                    if conflict_mode == CopyConflictMode::Replace && same_path(source, &candidate) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "A origem e o destino são o mesmo caminho. Use Copiar com outro nome para criar uma cópia.",
                                "The source and the destination are the same path. Use Copy with another name to create a copy."
                            ),
                        ));
                    }
                    protect_selected_source(&protected, &candidate)?;
                    // Only the first selected root may merge an existing target; duplicate basenames
                    // from other roots get unique targets so all selected content is preserved.
                    if conflict_mode == CopyConflictMode::Replace
                        && reserved.insert(name_key(&candidate))
                    {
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
                        protect_selected_source(&protected, t)?;
                        validate_destination_path(t, true)?;
                        absent = matches!(fs::symlink_metadata(t), Err(e) if e.kind() == io::ErrorKind::NotFound);
                    }
                    jobs.push((source.clone(), target, absent));
                } else {
                    if !meta.is_file() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "Arquivo especial (FIFO/socket/dispositivo) ignorado.",
                                "Special file (FIFO/socket/device) skipped."
                            ),
                        ));
                    }
                    let record = build_planned_file(
                        source.clone(),
                        target,
                        file_snapshot_with_id(source, &meta),
                        conflict_mode,
                        &protected,
                        DestParent::Unchecked,
                    )?;
                    log.metrics
                        .found_file(record.snapshot.len, &source.to_string_lossy());
                    plan.files.push(record);
                }
                Ok(())
            })();

            if let Err(err) = result {
                log.record_error(source, &err);
            }
        }

        let mut partial = walk_jobs(jobs, scanners, cancel, |_, local, job: ScanJob, enqueue| {
            if let Err(err) =
                Self::scan_directory(&job, local, enqueue, &protected, conflict_mode, log, cancel)
            {
                log.record_error(&job.0, &err);
            }
        });
        if cancel.is_cancelled() {
            return None;
        }
        // Uma pasta plana pode ter todo o inventário em um único leitor.
        if plan.files.is_empty()
            && let Some(first) = partial.iter_mut().find(|part| !part.files.is_empty())
        {
            std::mem::swap(&mut plan.files, &mut first.files);
        }
        plan.roots = roots;
        plan.files
            .reserve(partial.iter().map(|part| part.files.len()).sum());
        for part in partial {
            plan.files.extend(part.files);
            plan.directories.extend(part.directories);
        }
        Some(plan)
    }

    fn scan_directory(
        (src_dir, tgt_dir, tgt_absent): &ScanJob,
        plan: &mut OperationPlan,
        enqueue: &mut dyn FnMut(ScanJob),
        protected: &RootSet,
        conflict_mode: CopyConflictMode,
        log: &OperationLog,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let dir_meta = fs::symlink_metadata(src_dir)?;
        reject_symlink(&dir_meta)?;
        // O motor não percorre links. Um pacote .app copiado ou excluído
        // em partes poderia perder frameworks ou invalidar a assinatura.
        if crate::core::paths::is_application_bundle(src_dir) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                t!(
                    "Use o Finder para copiar ou excluir um aplicativo completo.",
                    "Use Finder to copy or delete an entire application."
                ),
            ));
        }
        plan.directories.push(PlannedDirectory {
            source: src_dir.clone(),
            target: tgt_dir.clone(),
            mode: file_mode(&dir_meta),
        });
        log.metrics.found_directory(&src_dir.to_string_lossy());

        // Cada sistema lista a pasta do seu jeito e já entrega tipo e retrato dos itens.
        scan_dir(src_dir, &mut |entry_res| {
            if cancel.is_cancelled() {
                return false;
            }
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    log.record_error(src_dir, &err);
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
                    if volume_id(src_dir, &dir_meta) != Some(snapshot.dev) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            t!(
                                "Unidade montada dentro da pasta. Seu conteúdo foi preservado.",
                                "Mounted volume inside this folder. Its contents were preserved."
                            ),
                        ));
                    }
                    // Pasta de destino que não existia: nada abaixo dela existe, e
                    // as conferências do destino ficam para a criação e a cópia.
                    let mut absent = *tgt_absent;
                    if let Some(ref t) = entry_target {
                        protect_selected_source(protected, t)?;
                        if !absent {
                            // A pasta-mãe foi conferida inteira ao entrar na fila.
                            absent = probe_destination_leaf(t, true)?.is_none();
                        }
                    }
                    enqueue((entry_path.clone(), entry_target, absent));
                } else if kind == EntryKind::File {
                    let record = build_planned_file(
                        entry_path.clone(),
                        entry_target,
                        snapshot,
                        conflict_mode,
                        protected,
                        if *tgt_absent {
                            DestParent::Absent
                        } else {
                            DestParent::Checked
                        },
                    )?;
                    log.metrics
                        .found_file(record.snapshot.len, &entry_path.to_string_lossy());
                    plan.files.push(record);
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        t!(
                            "Arquivo especial (FIFO/socket/dispositivo) ignorado.",
                            "Special file (FIFO/socket/device) skipped."
                        ),
                    ));
                }
                Ok(())
            })();

            if let Err(err) = entry_res {
                log.record_error(&entry_path, &err);
            }
            true
        })
    }

    fn copy_plan(
        plan: &mut OperationPlan,
        workers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        let metrics = &log.metrics;
        if plan.files.is_empty() {
            return;
        }
        // Escalonamento LPT só para os GRANDES (≥ 16 MiB): começam primeiro, eliminando a "cauda" em
        // que um arquivo gigante prende o fim da cópia. Os pequenos são intercalados por pasta
        // (`interleave_by_parent`) para as threads não disputarem a trava da mesma pasta.
        const LARGE: u64 = 16 << 20;
        // Os grandes saem da lista sem copiar o resto (a ordem dos pequenos fica a mesma).
        let mut large: Vec<PlannedFile> = plan
            .files
            .extract_if(.., |f| f.snapshot.len >= LARGE)
            .collect();
        large.sort_by_key(|f| std::cmp::Reverse(f.snapshot.len));
        let first_dest = plan.files.first().or_else(|| large.first()).and_then(|f| {
            let dir = f.target.as_deref()?.parent()?;
            Some((fs::metadata(dir).ok()?, dir, f.snapshot.dev))
        });
        let btrfs_dest = first_dest.as_ref().is_some_and(|(_, dir, _)| is_btrfs(dir));
        // btrfs: localidade por pasta e no máximo 8 workers (medido: 32 workers = 60% mais lento).
        // Origem no mesmo volume: a cópia é só referência (reflink), tudo metadado, e aí 4 rende
        // mais (medido em 123 mil arquivos: 1,14 s com 4, 1,28 s com 8, 1,37 s com 2).
        let same_volume = first_dest.as_ref().is_some_and(|(meta, dir, src_dev)| {
            file_snapshot_from_metadata(dir, meta).dev == *src_dev
        });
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
                    Err(err) => {
                        if written > 0 {
                            metrics.abandon(written);
                        }
                        if !cancel.is_cancelled() {
                            log.record_error(&file.source, &err);
                        }
                    }
                }
            },
        );
    }

    fn delete_plan(
        plan: &mut OperationPlan,
        workers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        let metrics = &log.metrics;
        log.phase(OperationPhase::Deleting);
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
        // Agrupamentos em muitas pastas não devem percorrer a seleção inteira a cada lote.
        let roots = std::mem::take(&mut plan.roots).into_iter().collect();
        for_each_batched(
            &units,
            workers,
            1,
            cancel,
            "gt-del-file",
            || (),
            |_, (_, unit)| {
                delete_unit(unit, &roots, cancel, &mut |file, res| match res {
                    Ok(()) => metrics
                        .complete_deleted_file(file.snapshot.len, &file.source.to_string_lossy()),
                    Err(err) => log.record_error(&file.source, &err),
                });
            },
        );

        if cancel.is_cancelled() {
            return;
        }

        // Barreira de profundidade de baixo para cima: filhos sempre antes dos pais.
        // Nunca remove recursivamente entradas não inventariadas (`fs::remove_dir` só remove pastas vazias).
        for dirs in plan.directory_levels(false).into_values().rev() {
            if cancel.is_cancelled() {
                return;
            }
            for_each_batched(
                &dirs,
                workers,
                16,
                cancel,
                "gt-del-dir",
                || (),
                |_, dir| {
                    let res = fs::symlink_metadata(dir).and_then(|m| {
                        reject_symlink(&m)?;
                        fs::remove_dir(dir)
                    });
                    match res {
                        Ok(()) => metrics.complete_directory(),
                        Err(err) => log.record_error(dir, &err),
                    }
                },
            );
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
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Destino ausente para cópia.",
                "Missing destination for the copy."
            ),
        )
    })?;
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Pasta de destino inválida.", "Invalid destination folder."),
        )
    })?;
    if file.existing_target.is_none()
        && copy_planned_file_unnamed(file, target, parent, copier, cancel, on_written)?
    {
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
                t!(
                    "A origem e o destino do arquivo são o mesmo caminho.",
                    "The source and the destination of the file are the same path."
                ),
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
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                        validate_destination_path(target, true)
                    }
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
            Err(err) => {
                return Err(validate_destination_path(target, false)
                    .err()
                    .unwrap_or(err));
            }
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
                t!(
                    "A origem e o destino do arquivo são o mesmo caminho.",
                    "The source and the destination of the file are the same path."
                ),
            );
        }
        let mut detail = validate_destination_path(target, false);
        if detail.is_ok() && file.conflict_mode == CopyConflictMode::Replace {
            detail = validate_destination_file(file);
        }
        detail.err().unwrap_or(err)
    };
    let Some(unnamed) = copier
        .copy_to_tmpfile(
            &mut src_file,
            &file.snapshot,
            &dir,
            name,
            cancel,
            on_written,
        )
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
    roots: &HashSet<PathBuf>,
    cancel: &CancelToken,
    done: &mut dyn FnMut(&PlannedFile, io::Result<()>),
) {
    if let Some(first) = unit.first()
        && let Some(parent) = first.source.parent()
    {
        let dir = first
            .source
            .ancestors()
            .find_map(|ancestor| roots.get(ancestor))
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
            .and_then(|root| open_dir_beneath(parent, std::slice::from_ref(root)));
        match dir {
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
    let name = file.source.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Nome de origem inválido.", "Invalid source name."),
        )
    })?;
    remove_file_at_checked(dir, name, &file.snapshot)
}

fn delete_planned_file(file: &PlannedFile) -> io::Result<()> {
    let meta = fs::symlink_metadata(&file.source)?;
    reject_symlink(&meta)?;
    let current = file_snapshot_from_metadata(&file.source, &meta);
    if !current.matches_content(&file.snapshot) {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
    }
    if current.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!(
                "O arquivo é somente leitura e foi preservado.",
                "The file is read-only and was preserved."
            ),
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

fn protect_selected_source(protected: &RootSet, target: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let target = &normalize_lexical(target);
    if protected.covers(target) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "O destino coincide com uma origem selecionada ou está dentro dela. A origem foi preservada; use Copiar com outro nome.",
                "The destination matches a selected source or is inside it. The source was preserved; use Copy with another name."
            ),
        ));
    }
    Ok(())
}

fn build_planned_file(
    source: PathBuf,
    target: Option<PathBuf>,
    snapshot: FileSnapshot,
    conflict_mode: CopyConflictMode,
    protected: &RootSet,
    parent: DestParent,
) -> io::Result<PlannedFile> {
    let mut existing_target = None;
    if let Some(ref t) = target {
        let same_path_error = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "A origem e o destino do arquivo são o mesmo caminho.",
                    "The source and the destination of the file are the same path."
                ),
            )
        };
        protect_selected_source(protected, t)?;
        match parent {
            DestParent::Absent => {}
            DestParent::Checked => {
                // Uma consulta só: o mesmo inode é a própria origem; senão vale como o destino existente.
                if let Some(m) = probe_destination_leaf(t, false)? {
                    let current = file_snapshot_from_metadata(t, &m);
                    // (0, 0): sistema sem número de inode (Windows sem o id do arquivo); aí não decide.
                    if current.dev == snapshot.dev
                        && current.ino == snapshot.ino
                        && (current.dev, current.ino) != (0, 0)
                    {
                        return Err(same_path_error());
                    }
                    if conflict_mode == CopyConflictMode::Replace {
                        // Com o identificador: é ele que reconhece, na hora de substituir, um
                        // destino trocado por outro de mesmo tamanho e data.
                        existing_target =
                            Some(existing_destination_snapshot(file_snapshot_with_id(t, &m))?);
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
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
    }
    Ok(())
}

fn validate_open_source(path: &Path, file: &fs::File, expected: &FileSnapshot) -> io::Result<()> {
    let meta = file.metadata()?;
    if meta.is_dir() {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
    }
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Arquivo especial (FIFO/socket/dispositivo) ignorado.",
                "Special file (FIFO/socket/device) skipped."
            ),
        ));
    }
    let current = file_snapshot_from_metadata(path, &meta);
    if !current.matches_content(expected) {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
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
            t!(
                "O destino existente é uma pasta, mas a origem é um arquivo.",
                "The existing destination is a folder, but the source is a file."
            ),
        ));
    }
    existing_destination_snapshot(file_snapshot_with_id(path, &meta)).map(Some)
}

fn existing_destination_snapshot(snap: FileSnapshot) -> io::Result<FileSnapshot> {
    if snap.is_read_only() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!(
                "O arquivo de destino é somente leitura e foi preservado.",
                "The destination file is read-only and was preserved."
            ),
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
                t!(
                    "Um arquivo apareceu no destino após o inventário e foi preservado. Atualize a lista e tente novamente.",
                    "A file appeared at the destination after the inventory and was preserved. Refresh the list and try again."
                )
            } else {
                t!(
                    "O arquivo de destino foi alterado ou removido após o inventário e foi preservado. Atualize a lista e tente novamente.",
                    "The destination file was changed or removed after the inventory and was preserved. Refresh the list and try again."
                )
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
                    t!(
                        "Uma pasta de destino coincide com um arquivo existente; o item foi preservado.",
                        "A destination folder matches an existing file; the item was preserved."
                    )
                } else {
                    t!(
                        "Um arquivo de destino coincide com uma pasta existente; a pasta foi preservada.",
                        "A destination file matches an existing folder; the folder was preserved."
                    )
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
                t!(
                    "Uma pasta de destino coincide com um arquivo existente; o item foi preservado.",
                    "A destination folder matches an existing file; the item was preserved."
                )
            } else {
                t!(
                    "Um arquivo de destino coincide com uma pasta existente; a pasta foi preservada.",
                    "A destination file matches an existing folder; the folder was preserved."
                )
            },
        ));
    }
    Ok(Some(meta))
}

fn link_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!(
            "Link ou junção ignorado; não é percorrido.",
            "Link or junction skipped; it is not traversed."
        ),
    )
}

fn reject_symlink(meta: &fs::Metadata) -> io::Result<()> {
    if is_link_or_reparse(meta) {
        return Err(link_error());
    }
    Ok(())
}
