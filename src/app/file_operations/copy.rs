//! Preparação das pastas e publicação atômica dos arquivos copiados.
use std::fs;
use std::io;
use std::path::Path;
use uuid::Uuid;

use super::copy_schedule::CopySchedule;
use super::validate::{probe_destination_path, validate_destination_path};
use super::{
    CopyConflictMode, Destination, FileOperationService, OperationLog, OperationPlan, PlannedFile,
};
use crate::core::operation_progress::{CancelToken, OperationPhase};
use crate::core::parallel::for_each_batched;
use crate::core::paths::normalize_lexical;
use crate::platform::copier::{
    NativeCopier, cancelled_error, make_dir_at, open_dir_no_symlinks, publish_tmpfile,
    rename_noreplace,
};
use crate::platform::fs_ops::{
    atomic_replace, is_btrfs, is_link_or_reparse, set_owner_rw_permissions, volume_id,
};

impl FileOperationService {
    pub(super) fn execute_copy(
        &self,
        plan: &OperationPlan,
        dest: Destination<'_>,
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
        for level in plan.directory_levels(|d| d.target.as_deref()).into_values() {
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
                |_, dir| {
                    let target = dir.target.as_deref().expect("pasta com destino");
                    match create_destination_dir(target) {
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
        if !cancel.is_cancelled() {
            let folder = match dest {
                Destination::Folder(path) => Some(path),
                Destination::BesideSource => None,
            };
            self.copy_plan(plan, folder, workers, log, cancel);
        }
    }

    fn copy_plan(
        &self,
        plan: &OperationPlan,
        dest: Option<&Path>,
        budget: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
        if plan.files.is_empty() {
            log.phase(OperationPhase::Copying);
            return;
        }
        let btrfs_dev = if let Some(dest) = dest
            && is_btrfs(dest)
        {
            fs::metadata(dest).ok().and_then(|m| volume_id(dest, &m))
        } else {
            None
        };
        // A fila reordena referências, sem mover o inventário. Só os itens do
        // primeiro trecho consultam o registro, inclusive em seleções mistas.
        let selected = &plan.files[..plan.root_files];
        let queue = CopySchedule::new(&plan.files, budget, btrfs_dev);
        let workers = queue.workers;
        log.metrics.set_copy_workers(workers);
        log.phase(OperationPhase::Copying);
        if cancel.is_cancelled() {
            return;
        }
        let preferred = (queue.prefer_performance && workers > 1)
            .then(crate::platform::linux::copy_affinity::performance_cpus)
            .flatten();

        // A fila distribui um arquivo ou um pequeno lote por vez. O cancelamento
        // continua sendo verificado antes de cada item.
        for_each_batched(
            &queue.files,
            workers,
            queue.batch,
            cancel,
            "gt-copy",
            || {
                let affinity = preferred
                    .as_deref()
                    .and_then(|cpus| crate::platform::linux::copy_affinity::prefer(cpus, workers));
                let mut copier = NativeCopier::new();
                copier.keep_source = plan.keep_source;
                copier.continuous_write = self.continuous_write;
                // A fila já traz os maiores arquivos a transferir primeiro.
                copier.configure_parallelism(
                    queue.files.iter().map(|file| file.snapshot.len),
                    workers,
                    budget,
                );
                (copier, affinity)
            },
            |(copier, _affinity), file| {
                queue.prefetch();
                let selected = selected.as_ptr_range().contains(&std::ptr::from_ref(*file));
                copy_and_count(file, selected, copier, log, cancel);
            },
        );
    }
}

/// Copia um arquivo da fila e atualiza o painel e o registro do desfazer.
fn copy_and_count(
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
    if file.existing_target.is_none()
        && copy_planned_file_unnamed(file, target, parent, copier, cancel, on_written)?
    {
        return Ok(());
    }
    file.validate_source()?;
    file.check_copy_paths(target)?;
    let mut src_file = file.open_source()?;
    let temp = parent.join(format!(".gt-{}.tmp", Uuid::new_v4().simple()));
    let result: io::Result<()> = (|| {
        copier.copy_to_new_file(&mut src_file, &file.snapshot, &temp, cancel, on_written)?;
        file.finish_read(src_file, cancel)?;
        file.validate_target(target)?;
        if file.conflict_mode == CopyConflictMode::Replace && file.existing_target.is_some() {
            atomic_replace(&temp, target)
        } else {
            rename_noreplace(&temp, target)
        }
    })();

    // Preserve o erro original se a remoção do temporário falhar.
    if result.is_err()
        && let Ok(meta) = fs::symlink_metadata(&temp)
        && !is_link_or_reparse(&meta)
    {
        set_owner_rw_permissions(&temp);
        let _ = fs::remove_file(&temp);
    }

    result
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
/// com recusa de link em qualquer componente e a pasta nasce dentro dela: um link trocado no
/// caminho no meio da operação não leva a criação para outro lugar.
/// Retorna `true` apenas quando esta chamada criou a pasta, nunca em uma mescla.
fn create_destination_dir(target: &Path) -> io::Result<bool> {
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let result = match open_dir_no_symlinks(&normalize_lexical(parent)) {
        Ok(Some(dir)) => make_dir_at(&dir, name),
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
    let mut src_file = file.open_source()?;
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
    file.finish_read(src_file, cancel)?;
    publish_tmpfile(&unnamed, &dir, name).map_err(name_taken)?;
    copier.keep_dest_dir(parent, dir);
    Ok(true)
}
