//! Exclusão dos arquivos inventariados e das pastas vazias, de baixo para cima.
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::validate::{reject_symlink, source_name, validate_destination_path};
use super::{FileOperationService, OperationLog, OperationPlan, PlannedFile};
use crate::core::operation_progress::{
    CancelToken, OperationPhase, OperationResult, ProgressCallback,
};
use crate::core::parallel::{IoJob, for_each_batched};
use crate::platform::copier::{open_dir_beneath, remove_directory_at, remove_file_at_checked};
use crate::platform::fs_ops::is_btrfs;

impl FileOperationService {
    /// Exclusão a partir de um inventário já feito (a etapa final de mover entre discos).
    pub(super) fn delete_from_plan(
        mut plan: OperationPlan,
        copied: Vec<(PathBuf, PathBuf)>,
        workers: usize,
        cancel: &CancelToken,
        refresh_interval_seconds: u64,
        started: std::time::Instant,
        callback: Option<ProgressCallback>,
    ) -> OperationResult {
        let job = IoJob::start();
        let mut log = OperationLog::start_at(callback, refresh_interval_seconds, started);
        for (source, target) in copied {
            // Uma pasta de origem removida já está completa, mesmo se outro item for cancelado.
            log.created.track(source, target, false);
        }
        // O inventário pode vir de vários leitores. A exclusão trabalha com cada pasta junta.
        plan.files
            .sort_by(|a, b| a.source.parent().cmp(&b.source.parent()));
        let total_bytes: u64 = plan.files.iter().map(|f| f.snapshot.len).sum();
        log.metrics.add_found_totals(
            plan.files.len() as u64,
            plan.directories.len() as u64,
            total_bytes,
        );
        if !cancel.is_cancelled() {
            Self::delete_plan(&mut plan, job.budget(workers), &log, cancel);
        }
        log.finish(cancel)
    }

    pub(super) fn delete_plan(
        plan: &mut OperationPlan,
        workers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) {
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
        let files = std::mem::take(&mut plan.files);
        // Agrupamentos em muitas pastas não devem percorrer a seleção inteira a cada lote.
        let roots: HashSet<_> = std::mem::take(&mut plan.roots).into_iter().collect();
        delete_files(&files, plan.root_files > 0, &roots, workers, log, cancel);
        delete_directories(plan, &roots, workers, log, cancel);
    }
}

fn delete_files(
    files: &[PlannedFile],
    track_roots: bool,
    roots: &HashSet<PathBuf>,
    workers: usize,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    // Unidades de trabalho de uma pasta só (a varredura já entrega os arquivos de cada pasta
    // juntos), em pedaços de até 256: cada thread apaga numa pasta diferente, sem disputar a
    // trava da mesma pasta. Ordenadas pelo número do pedaço: as primeiras partes de todas as
    // pastas antes das segundas, então duas threads só se encontram numa pasta enorme no fim.
    let mut units: Vec<(usize, &[PlannedFile])> = files
        .chunk_by(|a, b| a.source.parent() == b.source.parent())
        .flat_map(|run| run.chunks(256).enumerate())
        .collect();
    units.sort_by_key(|u| u.0);
    for_each_batched(
        &units,
        workers,
        1,
        cancel,
        "gt-del-file",
        || (),
        |_, (_, unit)| {
            // Arquivos irmãos de uma seleção normalizada são todos raízes ou todos filhos.
            let selected = track_roots && roots.contains(&unit[0].source);
            delete_unit(unit, roots, cancel, &mut |file, res| match res {
                Ok(()) => {
                    if selected {
                        log.created.commit(&file.source);
                    }
                    log.metrics
                        .complete_deleted_file(file.snapshot.len, &file.source);
                }
                Err(err) => log.record_error(&file.source, &err),
            });
        },
    );
}

fn delete_directories(
    plan: &OperationPlan,
    roots: &HashSet<PathBuf>,
    workers: usize,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    // Barreira de profundidade de baixo para cima: filhos sempre antes dos pais.
    // Nunca remove recursivamente entradas não inventariadas (`fs::remove_dir` só remove pastas vazias).
    for dirs in plan
        .directory_levels(|d| Some(&d.source))
        .into_values()
        .rev()
    {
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
            |_, dir| match delete_directory(&dir.source, roots) {
                Ok(()) => {
                    log.created.commit(&dir.source);
                    log.metrics.complete_directory();
                }
                Err(err) => log.record_error(&dir.source, &err),
            },
        );
    }
}

/// Abre a pasta-mãe por baixo da seleção. Se o sistema não suportar a
/// abertura por descritor, ainda é necessário recusar links nos ancestrais.
fn open_delete_parent(path: &Path, roots: &HashSet<PathBuf>) -> io::Result<Option<fs::File>> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let root = path
        .ancestors()
        .find_map(|ancestor| roots.get(ancestor))
        .ok_or(io::ErrorKind::InvalidInput)?;
    let dir = open_dir_beneath(parent, std::slice::from_ref(root))?;
    if dir.is_none() {
        validate_destination_path(parent, true)?;
    }
    Ok(dir)
}

fn delete_directory(path: &Path, roots: &HashSet<PathBuf>) -> io::Result<()> {
    if let Some(parent) = open_delete_parent(path, roots)? {
        return remove_directory_at(&parent, source_name(path)?);
    }
    reject_symlink(&fs::symlink_metadata(path)?)?;
    fs::remove_dir(path)
}

/// Abre a pasta uma única vez para todos os arquivos do lote.
fn delete_unit(
    unit: &[PlannedFile],
    roots: &HashSet<PathBuf>,
    cancel: &CancelToken,
    done: &mut dyn FnMut(&PlannedFile, io::Result<()>),
) {
    let Some(first) = unit.first() else { return };
    let parent = open_delete_parent(&first.source, roots);
    for file in unit {
        if cancel.is_cancelled() {
            return;
        }
        let result = match &parent {
            Ok(dir) => delete_planned_file(dir.as_ref(), file),
            Err(err) => Err(io::Error::new(err.kind(), err.to_string())),
        };
        done(file, result);
    }
}

fn delete_planned_file(dir: Option<&fs::File>, file: &PlannedFile) -> io::Result<()> {
    if let Some(dir) = dir {
        return remove_file_at_checked(dir, source_name(&file.source)?, &file.snapshot);
    }
    let current = file.validate_source()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::operation_progress::OperationProgress;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn deleting_empty_directories_rejects_an_ancestor_swapped_for_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("selected");
        let outside = dir.path().join("outside");
        fs::create_dir_all(root.join("nested/empty")).unwrap();
        fs::create_dir_all(outside.join("empty")).unwrap();

        let nested = root.join("nested");
        let link_target = outside.clone();
        let swapped = AtomicBool::new(false);
        let result = FileOperationService::buffered(1, 1, 1).delete_items(
            std::slice::from_ref(&root),
            CancelToken::new(),
            Some(move |p: OperationProgress| {
                if p.phase == OperationPhase::Deleting && !swapped.swap(true, Ordering::SeqCst) {
                    fs::rename(&nested, nested.with_file_name("original")).unwrap();
                    std::os::unix::fs::symlink(&link_target, &nested).unwrap();
                }
            }),
        );
        assert!(!result.errors.is_empty());
        assert!(outside.join("empty").is_dir());
        assert!(root.join("original/empty").is_dir());
    }
}
