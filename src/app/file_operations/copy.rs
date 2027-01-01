//! Preparação das pastas, execução multi-pista (banda × IOPS) e publicação atômica dos arquivos.
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::copy_schedule::{CopySchedule, ScheduleMode};
use super::small_coupled::run_small_coupled;
use super::small_pipeline::{SmallPipelineConfig, run_small_pipeline};
use super::validate::{probe_destination_path, validate_destination_path};
use super::{
    CopyConflictMode, Destination, FileOperationService, OperationLog, OperationPlan, PlannedFile,
};
use crate::core::operation_progress::{CancelToken, OperationPhase};
use crate::core::parallel::for_each_batched;
use crate::core::paths::normalize_lexical;
use crate::platform::DirCache;
use crate::platform::copier::{
    NativeCopier, cancelled_error, check_parent, create_file, create_link, make_dir_at,
    open_dir_no_symlinks, publish_tmpfile, replace_tmpfile, with_named_temp,
};
use crate::platform::linux::copy_affinity;
use crate::platform::linux::storage_topology::CopyTopology;

impl FileOperationService {
    pub(super) fn execute_copy(
        &self,
        plan: &OperationPlan,
        dest: Destination<'_>,
        scanners: usize,
        workers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        if plan.files.is_empty() && plan.directories.is_empty() {
            return;
        }
        // Uma duplicação nunca recria um pai que sumiu depois da varredura.
        if let Destination::Folder(path) = dest
            && let Err(err) = ensure_destination_dir(path)
        {
            log.record_error(path, &err);
            return;
        }
        // Os pais são criados antes dos filhos, em paralelo dentro do mesmo nível.
        // Cada thread mantém o último descritor `O_PATH` da pasta-mãe aberta sem seguir links.
        let parent = match dest {
            Destination::Folder(path) => Some(path),
            Destination::BesideSource => plan.directories.first().and_then(|d| d.source.parent()),
        };
        let (dir_workers, affinity) =
            copy_affinity::directory_pool(parent, plan.directories.len(), workers);
        for level in plan.directory_levels(|d| d.target.as_deref()).into_values() {
            if cancel.is_cancelled() {
                break;
            }
            for_each_batched(
                &level,
                dir_workers,
                16,
                cancel,
                "gt-mkdir",
                DirCache::default,
                |dir_cache, dir| {
                    let target = dir.target.as_deref().expect("pasta com destino");
                    match create_destination_dir(target, dir_cache) {
                        Ok(created) => {
                            if created {
                                restrict_dir_mode(target, dir.mode);
                                log.created.commit(&dir.source);
                            } else {
                                // Até uma mescla inesperada abaixo da raiz torna o desfazer inseguro.
                                log.created.reject(&dir.source);
                            }
                            log.metrics.complete_directory();
                        }
                        Err(err) => {
                            log.created.reject(&dir.source);
                            log.record_error(target, &err);
                        }
                    }
                },
            );
        }
        drop(affinity);
        if !cancel.is_cancelled() {
            let folder = match dest {
                Destination::Folder(path) => Some(path),
                Destination::BesideSource => None,
            };
            self.copy_plan(plan, folder, scanners, workers, log, cancel);
        }
    }

    fn copy_plan(
        &self,
        plan: &OperationPlan,
        dest: Option<&Path>,
        scanners_budget: usize,
        budget: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        if plan.files.is_empty() {
            log.phase(OperationPhase::Copying);
            return;
        }
        let topology = detect_copy_topology(&plan.files[0], dest);
        // A fila reordena referências, sem mover o inventário. Só os itens do
        // primeiro trecho consultam o registro, inclusive em seleções mistas.
        let selected = &plan.files[..plan.root_files];
        let schedule = CopySchedule::new(&plan.files, budget, scanners_budget, topology);
        log.metrics.set_copy_workers(schedule.reported_workers);
        log.phase(OperationPhase::Copying);
        if cancel.is_cancelled() {
            return;
        }
        let topo = schedule.topology;
        let prefer_pcores = schedule.prefer_performance;

        match schedule.mode {
            ScheduleMode::Flat {
                files,
                batch,
                workers,
                stripe_workers,
                parallel_single,
            } => {
                let preferred = (prefer_pcores && workers > 1)
                    .then(copy_affinity::performance_cpus)
                    .flatten();
                for_each_batched(
                    &files,
                    workers,
                    batch,
                    cancel,
                    "gt-copy",
                    || {
                        let affinity = preferred
                            .as_deref()
                            .and_then(|cpus| copy_affinity::prefer(cpus, workers));
                        let mut copier = self.make_copier(plan.keep_source, topo);
                        copier.configure_parallelism(
                            files.iter().map(|f| f.snapshot.len),
                            workers,
                            budget,
                        );
                        if parallel_single {
                            copier.parallel_ranges = true;
                        }
                        copier.stripe_workers = stripe_workers;
                        (copier, affinity)
                    },
                    |(copier, _affinity), file| {
                        let is_selected =
                            selected.as_ptr_range().contains(&std::ptr::from_ref(*file));
                        copy_and_count(file, is_selected, copier, log, cancel);
                    },
                );
            }
            ScheduleMode::SmallPool {
                chunks,
                medium,
                read_workers,
                write_workers,
                decoupled,
            } => {
                let next_med = AtomicUsize::new(0);
                let cfg = SmallPipelineConfig {
                    chunks: &chunks,
                    read_workers,
                    write_workers,
                    selected,
                    prefer_pcores,
                    topology: topo,
                    keep_source: plan.keep_source,
                };
                let on_idle = |copier: &mut NativeCopier| {
                    copier.continuous_write = self.continuous_write;
                    drain_slice(&medium, &next_med, selected, copier, log, cancel);
                };
                if decoupled {
                    run_small_pipeline(cfg, log, cancel, on_idle);
                } else {
                    run_small_coupled(cfg, log, cancel, on_idle);
                }
            }
            ScheduleMode::BandwidthPool {
                large,
                medium,
                workers,
                dominant_stripes,
                dominant_parallel,
            } => {
                self.run_bandwidth_pool(
                    &large,
                    &medium,
                    workers,
                    budget,
                    dominant_stripes,
                    dominant_parallel,
                    prefer_pcores,
                    plan.keep_source,
                    topo,
                    selected,
                    log,
                    cancel,
                );
            }
            ScheduleMode::CoScheduled {
                large,
                medium,
                small_chunks,
                bw_workers,
                dominant_stripes,
                dominant_parallel,
                sm_read_workers,
                sm_write_workers,
                sm_decoupled,
            } => {
                let next_large = AtomicUsize::new(0);
                let next_med = AtomicUsize::new(0);
                let preferred = prefer_pcores
                    .then(copy_affinity::performance_cpus)
                    .flatten();

                std::thread::scope(|scope| {
                    // Pista 1 (Banda): inicia imediatamente os arquivos grandes (e depois os médios).
                    for idx in 0..bw_workers {
                        let large = &large;
                        let medium = &medium;
                        let next_large = &next_large;
                        let next_med = &next_med;
                        let preferred = preferred.as_deref();
                        let _ = std::thread::Builder::new()
                            .name(format!("gt-copy-bw-{idx}"))
                            .spawn_scoped(scope, move || {
                                let _affinity = preferred
                                    .and_then(|cpus| copy_affinity::prefer(cpus, bw_workers));
                                let mut copier = self.make_copier(plan.keep_source, topo);
                                copier.configure_parallelism(
                                    large.iter().map(|f| f.snapshot.len),
                                    bw_workers,
                                    budget,
                                );
                                drain_large_then_medium(
                                    large,
                                    medium,
                                    next_large,
                                    next_med,
                                    dominant_stripes,
                                    dominant_parallel,
                                    selected,
                                    &mut copier,
                                    log,
                                    cancel,
                                );
                            });
                    }

                    // Pista 2 (IOPS): drena todos os arquivos pequenos em paralelo à pista de banda.
                    // Ao concluir os pequenos, os executores roubam imediatamente médios e grandes.
                    let sm_cfg = SmallPipelineConfig {
                        chunks: &small_chunks,
                        read_workers: sm_read_workers,
                        write_workers: sm_write_workers,
                        selected,
                        prefer_pcores,
                        topology: topo,
                        keep_source: plan.keep_source,
                    };
                    let on_idle = |copier: &mut NativeCopier| {
                        copier.continuous_write = self.continuous_write;
                        copier.configure_parallelism(
                            large.iter().map(|f| f.snapshot.len),
                            bw_workers + sm_write_workers,
                            budget,
                        );
                        drain_slice(&medium, &next_med, selected, copier, log, cancel);
                        drain_large_then_medium(
                            &large,
                            &[],
                            &next_large,
                            &next_med,
                            1,
                            false,
                            selected,
                            copier,
                            log,
                            cancel,
                        );
                    };
                    if sm_decoupled {
                        run_small_pipeline(sm_cfg, log, cancel, on_idle);
                    } else {
                        run_small_coupled(sm_cfg, log, cancel, on_idle);
                    }
                });
            }
            ScheduleMode::PhasedBandwidthThenSmall {
                large,
                medium,
                small_chunks,
                bw_workers,
                dominant_stripes,
                dominant_parallel,
                sm_read_workers,
                sm_write_workers,
                sm_decoupled,
            } => {
                self.run_bandwidth_pool(
                    &large,
                    &medium,
                    bw_workers,
                    budget,
                    dominant_stripes,
                    dominant_parallel,
                    prefer_pcores,
                    plan.keep_source,
                    topo,
                    selected,
                    log,
                    cancel,
                );
                if !cancel.is_cancelled() {
                    let sm_cfg = SmallPipelineConfig {
                        chunks: &small_chunks,
                        read_workers: sm_read_workers,
                        write_workers: sm_write_workers,
                        selected,
                        prefer_pcores,
                        topology: topo,
                        keep_source: plan.keep_source,
                    };
                    if sm_decoupled {
                        run_small_pipeline(sm_cfg, log, cancel, |_| {});
                    } else {
                        run_small_coupled(sm_cfg, log, cancel, |_| {});
                    }
                }
            }
        }
    }

    fn make_copier(&self, keep_source: bool, topology: Option<CopyTopology>) -> NativeCopier {
        let mut copier = NativeCopier::new();
        copier.keep_source = keep_source;
        copier.continuous_write = self.continuous_write;
        if let Some(topo) = topology {
            copier.apply_topology(topo);
        }
        copier
    }

    #[allow(clippy::too_many_arguments)]
    fn run_bandwidth_pool(
        &self,
        large: &[&PlannedFile],
        medium: &[&PlannedFile],
        workers: usize,
        budget: usize,
        dominant_stripes: usize,
        dominant_parallel: bool,
        prefer_pcores: bool,
        keep_source: bool,
        topology: Option<CopyTopology>,
        selected: &[PlannedFile],
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        let next_large = AtomicUsize::new(0);
        let next_med = AtomicUsize::new(0);
        let preferred = (prefer_pcores && workers > 1)
            .then(copy_affinity::performance_cpus)
            .flatten();
        let workers = workers.max(1);

        if workers == 1 {
            let mut copier = self.make_copier(keep_source, topology);
            copier.configure_parallelism(large.iter().map(|f| f.snapshot.len), 1, budget);
            drain_large_then_medium(
                large,
                medium,
                &next_large,
                &next_med,
                dominant_stripes,
                dominant_parallel,
                selected,
                &mut copier,
                log,
                cancel,
            );
            return;
        }

        std::thread::scope(|scope| {
            for idx in 0..workers {
                let next_large = &next_large;
                let next_med = &next_med;
                let preferred = preferred.as_deref();
                let spawned = std::thread::Builder::new()
                    .name(format!("gt-copy-bw-{idx}"))
                    .spawn_scoped(scope, move || {
                        let _affinity =
                            preferred.and_then(|cpus| copy_affinity::prefer(cpus, workers));
                        let mut copier = self.make_copier(keep_source, topology);
                        copier.configure_parallelism(
                            large.iter().map(|f| f.snapshot.len),
                            workers,
                            budget,
                        );
                        drain_large_then_medium(
                            large,
                            medium,
                            next_large,
                            next_med,
                            dominant_stripes,
                            dominant_parallel,
                            selected,
                            &mut copier,
                            log,
                            cancel,
                        );
                    });
                if spawned.is_err() && idx == 0 {
                    let mut copier = self.make_copier(keep_source, topology);
                    copier.configure_parallelism(large.iter().map(|f| f.snapshot.len), 1, budget);
                    drain_large_then_medium(
                        large,
                        medium,
                        next_large,
                        next_med,
                        dominant_stripes,
                        dominant_parallel,
                        selected,
                        &mut copier,
                        log,
                        cancel,
                    );
                }
            }
        });
    }
}

fn detect_copy_topology(first: &PlannedFile, dest: Option<&Path>) -> Option<CopyTopology> {
    let dst_dir = dest.or_else(|| first.target.as_deref().and_then(Path::parent))?;
    let src_probe = first.source.parent().unwrap_or(&first.source);
    CopyTopology::detect(src_probe, dst_dir)
}

#[allow(clippy::too_many_arguments)]
fn drain_large_then_medium(
    large: &[&PlannedFile],
    medium: &[&PlannedFile],
    next_large: &AtomicUsize,
    next_med: &AtomicUsize,
    dominant_stripes: usize,
    dominant_parallel: bool,
    selected: &[PlannedFile],
    copier: &mut NativeCopier,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let base_parallel = copier.parallel_ranges;
    let selected_range = selected.as_ptr_range();
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let idx = next_large.fetch_add(1, Ordering::Relaxed);
        let Some(&file) = large.get(idx) else { break };
        // Só o arquivo dominante (índice 0) recebe boost extra de faixas ou pipeline dedicado.
        if idx == 0 {
            copier.stripe_workers = dominant_stripes;
            copier.parallel_ranges = base_parallel || dominant_parallel;
        } else {
            copier.stripe_workers = 1;
            copier.parallel_ranges = base_parallel;
        }
        let is_selected = selected_range.contains(&std::ptr::from_ref(file));
        copy_and_count(file, is_selected, copier, log, cancel);
    }
    copier.stripe_workers = 1;
    copier.parallel_ranges = base_parallel;
    drain_slice(medium, next_med, selected, copier, log, cancel);
}

fn drain_slice(
    files: &[&PlannedFile],
    next: &AtomicUsize,
    selected: &[PlannedFile],
    copier: &mut NativeCopier,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let selected_range = selected.as_ptr_range();
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let idx = next.fetch_add(1, Ordering::Relaxed);
        let Some(&file) = files.get(idx) else { break };
        let is_selected = selected_range.contains(&std::ptr::from_ref(file));
        copy_and_count(file, is_selected, copier, log, cancel);
    }
}

/// Copia um arquivo da fila e atualiza o painel e o registro do desfazer.
pub(super) fn copy_and_count(
    file: &PlannedFile,
    selected: bool,
    copier: &mut NativeCopier,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let metrics = &log.metrics;
    metrics.current_path(&file.source);
    let mut written: u64 = 0;
    let result = copy_planned_file(file, copier, cancel, &mut |delta| {
        written += delta;
        metrics.written(delta);
        Ok(())
    });
    match result {
        Ok(()) => {
            if selected {
                log.created.commit(&file.source);
            }
            metrics.complete_file(file.snapshot.len, false);
        }
        Err(err) => {
            if written > 0 {
                metrics.abandon(written);
            }
            if !cancel.is_cancelled() {
                log.record_error(&file.source, &err);
            }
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
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    if file.snapshot.is_link() {
        // Um link ou um arquivo no caminho até a pasta tem uma mensagem própria.
        return copy_link(file, target, cancel, on_written)
            .map_err(|err| validate_destination_path(parent, true).err().unwrap_or(err));
    }
    if copy_planned_file_unnamed(file, target, parent, copier, cancel, on_written)? {
        return Ok(());
    }
    file.validate_source()?;
    file.check_copy_paths(target)?;
    let mut src_file = file.open_source()?;
    let replace = file.conflict_mode == CopyConflictMode::Replace && file.existing_target.is_some();
    with_named_temp(
        target,
        replace,
        create_file,
        |dst, temp| {
            copier.fill(
                &mut src_file,
                &file.snapshot,
                dst,
                cancel,
                on_written,
                Some(temp),
            )?;
            file.finish_read(src_file, cancel)
        },
        |dir, name| {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            file.validate_replacement_at(dir, name)
        },
    )
}

/// Como no `cp -a`, recria o próprio link com o mesmo texto, sem olhar para onde ele aponta.
fn copy_link<F>(
    file: &PlannedFile,
    target: &Path,
    cancel: &CancelToken,
    on_written: &mut F,
) -> io::Result<()>
where
    F: FnMut(u64) -> Result<(), io::Error>,
{
    let text = fs::read_link(&file.source)?;
    // O texto de um link nunca muda. Se ainda é o do inventário, foi dele a leitura.
    file.validate_source()?;
    with_named_temp(
        target,
        file.existing_target.is_some(),
        |dir, temp| create_link(dir, temp, &text, &file.snapshot),
        |_, _| on_written(file.snapshot.len),
        |dir, name| {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            file.validate_replacement_at(dir, name)
        },
    )
}

/// A pasta já existente foi conferida. Só é preciso conferir de novo após criar.
fn ensure_destination_dir(target: &Path) -> io::Result<()> {
    if probe_destination_path(target, true)?.is_none() {
        fs::create_dir_all(target)?;
        validate_destination_path(target, true)?;
    }
    Ok(())
}

/// A pasta nova nasce com o padrão do sistema (0777 menos a umask); uma origem fechada (0700) não
/// pode virar 0755 na cópia. Só restringe: nunca alarga e mantém o dono com acesso para preenchê-la.
fn restrict_dir_mode(target: &Path, source_mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::symlink_metadata(target)
        && meta.is_dir()
    {
        // Os bits especiais (setgid herdado da pasta mãe) ficam como estão.
        let current = meta.permissions().mode() & 0o7777;
        let wanted = current & (source_mode | 0o7700);
        if wanted != current {
            let _ = fs::set_permissions(target, fs::Permissions::from_mode(wanted));
        }
    }
}

/// Cria uma pasta de destino cuja mãe já existe (a criação vai nível por nível). A mãe é aberta
/// com recusa de link em qualquer componente e reaproveitada no cache local do executor.
/// Retorna `true` apenas quando esta chamada criou a pasta, nunca em uma mescla.
fn create_destination_dir(target: &Path, dir_cache: &mut DirCache) -> io::Result<bool> {
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let result =
        match dir_cache.get_or_open(parent, |p| open_dir_no_symlinks(&normalize_lexical(p))) {
            Ok(Some(dir)) => make_dir_at(dir, name),
            Ok(None) => {
                validate_destination_path(target, true)?;
                fs::create_dir(target).and_then(|_| validate_destination_path(target, true))
            }
            Err(err) => return Err(validate_destination_path(target, true).err().unwrap_or(err)),
        };
    match result {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            validate_destination_path(target, true).map(|_| false)
        }
        Err(err) => Err(err),
    }
}

/// A pasta é aberta sem seguir links. Um nome novo nunca substitui algo que apareceu depois
/// da varredura. A substituição explícita confere o arquivo antes e depois da transferência.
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
    // A pasta do arquivo anterior já está aberta sem seguir links.
    let dir = match copier.take_dest_dir(parent) {
        Some(dir) => dir,
        None => {
            copier.clear_dest_dir();
            match open_dir_no_symlinks(&normalize_lexical(parent)) {
                Ok(Some(dir)) => dir,
                Ok(None) => return Ok(false),
                // Link no caminho ou arquivo onde devia haver pasta: a conferência por componente dá a
                // mensagem certa.
                Err(err) => {
                    return Err(validate_destination_path(target, false)
                        .err()
                        .unwrap_or(err));
                }
            }
        }
    };
    let replace = file.conflict_mode == CopyConflictMode::Replace && file.existing_target.is_some();
    if replace {
        file.validate_replacement_at(&dir, name)?;
    }
    // Sem `lstat` antes: abrir sem seguir link e conferir o descritor (tipo, tamanho, data) cobre o mesmo.
    let (mut src_file, src_blocks) = file.open_source_with_blocks()?;
    // O nome já em uso é detectado na publicação, sem sobrescrever nada.
    let name_taken = |err: io::Error| {
        if err.kind() != io::ErrorKind::AlreadyExists {
            return err;
        }
        // Já existe algo com o nome: as conferências de sempre dizem o quê (a própria origem, pasta,
        // link, arquivo novo). Nada foi tocado, então conferir só agora não muda o resultado.
        file.check_copy_paths(target).err().unwrap_or(err)
    };
    let Some(unnamed) = copier
        .copy_to_tmpfile_with_blocks(
            &mut src_file,
            &file.snapshot,
            Some(src_blocks),
            &dir,
            cancel,
            on_written,
        )
        .map_err(name_taken)?
    else {
        return Ok(false);
    };
    file.finish_read(src_file, cancel)?;
    if replace {
        // O descritor em cache pode ter sido renomeado durante a leitura. Resolva a
        // pasta novamente sem seguir links, depois confira e troque o nome nela.
        replace_tmpfile(&unnamed, &dir, parent, name, || {
            file.validate_replacement_at(&dir, name)?;
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            Ok(())
        })?;
    } else {
        check_parent(&dir, parent)?;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        publish_tmpfile(&unnamed, &dir, name).map_err(name_taken)?;
    }
    copier.keep_dest_dir(parent, dir);
    Ok(true)
}
