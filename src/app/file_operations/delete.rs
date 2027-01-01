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
use crate::platform::linux::copy_affinity;

impl OperationPlan {
    /// O mtime da cópia é o do arquivo original. O ctime local também muda se
    /// alguém substituir um arquivo ou restaurar a data após editar seu conteúdo.
    /// Fazemos essa verificação extra só ao desfazer, antes da primeira remoção.
    pub(super) fn can_undo_copy(
        &self,
        completed: jiff::Timestamp,
        readers: usize,
        log: &OperationLog,
        cancel: &CancelToken,
    ) -> bool {
        use std::os::unix::fs::MetadataExt;
        let check = |path: &Path, link: bool| {
            let result = fs::symlink_metadata(path).and_then(|meta| {
                if !link {
                    reject_symlink(&meta)?;
                }
                let changed = jiff::Timestamp::new(meta.ctime(), meta.ctime_nsec() as i32)
                    .map_err(io::Error::other)?;
                if changed > completed {
                    return Err(io::Error::other(t!(
                        "A cópia foi alterada. Nenhum item foi excluído ao desfazer.",
                        "The copy changed. Undo did not delete any items."
                    )));
                }
                Ok(())
            });
            if let Err(e) = result {
                log.record_error(path, &e);
            }
        };
        if log.metrics.snapshot().errors != 0 {
            return false;
        }
        for_each_batched(
            &self.directories,
            readers,
            64,
            cancel,
            "gt-undo-dir",
            || (),
            |_, d| check(&d.source, false),
        );
        for_each_batched(
            &self.files,
            readers,
            64,
            cancel,
            "gt-undo-file",
            || (),
            |_, f| check(&f.source, f.snapshot.is_link()),
        );
        !cancel.is_cancelled() && log.metrics.snapshot().errors == 0
    }
}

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
        // Cada leitor entrega os filhos da pasta juntos. A fila da cópia só reordenou
        // referências, então os mesmos lotes continuam válidos para a exclusão.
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
        // Em lotes grandes com poucos executores a latência de cada unlinkat pesa mais.
        // As threads de arquivos e pastas herdam a preferência. A guarda restaura a
        // máscara original ao encerrar a exclusão, inclusive no cancelamento.
        let _affinity = (files.len() >= 1024 && workers <= 4)
            .then(copy_affinity::performance_cpus)
            .flatten()
            .and_then(|cpus| copy_affinity::prefer(&cpus, workers));
        // Agrupamentos em muitas pastas não devem percorrer a seleção inteira a cada lote.
        let roots: HashSet<_> = std::mem::take(&mut plan.roots).into_iter().collect();
        delete_files(&files, plan.root_files > 0, &roots, workers, log, cancel);
        delete_directories(plan, &roots, workers, log, cancel);
    }
}

/// O intervalo de revalidação da pasta independe do tamanho do lote.
const REOPEN_AFTER: usize = 256;

/// Até quatro lotes por sequência de arquivos irmãos.
fn delete_batch_size(files: usize) -> usize {
    files.div_ceil(4).max(REOPEN_AFTER)
}

fn delete_files(
    files: &[PlannedFile],
    track_roots: bool,
    roots: &HashSet<PathBuf>,
    workers: usize,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    // Comece pelos lotes maiores. Com poucos executores, intercale as pastas
    // para que todos não esperem pela trava da maior pasta ao mesmo tempo.
    let mut units: Vec<_> = files
        .chunk_by(|a, b| {
            a.source.parent().map(Path::as_os_str) == b.source.parent().map(Path::as_os_str)
        })
        .flat_map(|run| run.chunks(delete_batch_size(run.len())).enumerate())
        .collect();
    if workers <= 4 {
        units.sort_by_key(|(part, unit)| (*part, std::cmp::Reverse(unit.len())));
    } else {
        units.sort_unstable_by_key(|(_, unit)| std::cmp::Reverse(unit.len()));
    }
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
    let parent = plan.directories.first().and_then(|d| d.source.parent());
    let (workers, _affinity) =
        copy_affinity::directory_pool(parent, plan.directories.len(), workers);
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
    let root = if roots.len() == 1 {
        // Uma árvore inteira: uma comparação de prefixo por lote, inclusive
        // nas pastas profundas. O limite continua sendo um componente completo.
        roots.iter().next().filter(|root| path.starts_with(root))
    } else {
        path.ancestors().find_map(|ancestor| roots.get(ancestor))
    }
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

/// Cada grupo usa a mesma pasta aberta. Revalide o caminho entre grupos.
fn delete_unit(
    unit: &[PlannedFile],
    roots: &HashSet<PathBuf>,
    cancel: &CancelToken,
    done: &mut dyn FnMut(&PlannedFile, io::Result<()>),
) {
    for group in unit.chunks(REOPEN_AFTER) {
        if cancel.is_cancelled() {
            return;
        }
        let parent = open_delete_parent(&group[0].source, roots);
        for file in group {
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
}

fn delete_planned_file(dir: Option<&fs::File>, file: &PlannedFile) -> io::Result<()> {
    if let Some(dir) = dir {
        return remove_file_at_checked(dir, source_name(&file.source)?, &file.snapshot);
    }
    file.validate_source()?;
    fs::remove_file(&file.source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::operation_progress::OperationProgress;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn delete_batches_limit_contention_in_large_folders() {
        for count in [1, 256, 257, 1024, 1025, 6225, 100_000] {
            let size = delete_batch_size(count);
            assert!(size >= 256);
            assert!(count.div_ceil(size) <= 4);
        }
        assert_eq!(delete_batch_size(10_000), 2500);
    }

    #[test]
    fn a_single_root_never_accepts_a_sibling_with_the_same_name_prefix() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = HashSet::from([tmp.path().join("selected")]);
        let other = tmp.path().join("selected-copy");
        fs::create_dir(&other).unwrap();
        assert_eq!(
            open_delete_parent(&other.join("data"), &roots)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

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
