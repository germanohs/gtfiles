//! Renomeação no próprio volume e cópia seguida de exclusão nos demais casos.
use super::validate::{probe_destination_path, source_metadata};
use super::{CopyConflictMode, FileOperationService, OperationLog, TransferNames};
use crate::core::operation_progress::{
    CancelToken, OperationPhase, OperationProgress, OperationResult, ProgressCallback,
};
use crate::core::paths::{
    normalize_lexical, normalize_roots, unique_path, validate_operation_paths,
};
use crate::core::settings::OperationProfile;
use crate::platform::copier::rename_noreplace;
use crate::platform::fs_ops::{check_exact_path, flush_filesystem, volume_id};
use crate::platform::paths::name_key;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl FileOperationService {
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
        Self::buffered(scanners, workers, refresh_interval_seconds).move_to(
            paths,
            destination,
            cancel,
            conflict_mode,
            on_progress,
        )
    }

    pub fn move_to<F>(
        &self,
        paths: &[PathBuf],
        destination: &Path,
        cancel: CancelToken,
        conflict_mode: CopyConflictMode,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        self.move_with_names(
            paths,
            destination,
            cancel,
            conflict_mode,
            cb,
            TransferNames::default(),
        )
    }

    /// Desfaz movimentos para a mesma pasta de origem, preservando os nomes originais.
    /// Se o nome foi ocupado depois, escolhe um nome livre, sem substituir nada.
    pub fn move_back<F>(
        &self,
        items: &[(PathBuf, PathBuf)],
        destination: &Path,
        cancel: CancelToken,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        let mut names = TransferNames::default();
        let mut paths = Vec::with_capacity(items.len());
        let parent = normalize_lexical(destination);
        for (original, current) in items {
            let Some(name) = original.file_name().filter(|_| {
                original.is_absolute()
                    && current.is_absolute()
                    && current.file_name().is_some()
                    && normalize_lexical(original).parent() == Some(&parent)
                    && check_exact_path(original).is_ok()
            }) else {
                return OperationLog::start(cb, self.profile.refresh_interval_seconds).reject(
                    t!(
                        "Caminho inválido para desfazer a movimentação.",
                        "Invalid path for undoing the move."
                    ),
                    &cancel,
                );
            };
            let current = normalize_lexical(current);
            names.originals.insert(current.clone(), name.to_owned());
            paths.push(current);
        }
        self.move_with_names(
            &paths,
            destination,
            cancel,
            CopyConflictMode::Rename,
            cb,
            names,
        )
    }

    fn move_with_names(
        &self,
        paths: &[PathBuf],
        destination: &Path,
        cancel: CancelToken,
        conflict_mode: CopyConflictMode,
        cb: Option<ProgressCallback>,
        mut names: TransferNames,
    ) -> OperationResult {
        let OperationProfile {
            workers,
            refresh_interval_seconds,
            ..
        } = self.profile;
        let started = std::time::Instant::now();
        if let Err(error) = validate_operation_paths(paths, Some(destination)) {
            return OperationLog::start(cb, refresh_interval_seconds).reject(error, &cancel);
        }
        let dest = normalize_lexical(destination);
        let mut errors: Vec<String> = Vec::new();
        let mut created = Vec::new();
        let mut slow: Vec<PathBuf> = Vec::new();
        // A cópia dos itens restantes não pode substituir itens que já estão no destino
        // nem os que acabaram de ser renomeados por esta operação.
        let mut moved = HashSet::<PathBuf>::new();

        let destination_meta = check_exact_path(&dest)
            .and_then(|_| probe_destination_path(&dest, true))
            .and_then(|meta| meta.ok_or_else(|| io::ErrorKind::NotFound.into()));
        match destination_meta {
            Err(err) => errors.push(format!("{}: {err}", dest.display())),
            Ok(meta) => {
                let dest_dev = volume_id(&dest, &meta);
                for src in normalize_roots(paths) {
                    if cancel.is_cancelled() {
                        break;
                    }
                    if src.parent() == Some(dest.as_path()) {
                        moved.insert(name_key(&src));
                        errors.push(tf!(
                            "{}: O item já está na pasta de destino.",
                            "{}: The item is already in the destination folder.",
                            src.display()
                        ));
                        continue;
                    }
                    match try_rename(&src, &dest, dest_dev, conflict_mode, &mut names) {
                        Ok(Some(target)) => {
                            moved.insert(name_key(&target));
                            created.push((src, target));
                        }
                        Ok(None) => slow.push(src),
                        Err(err) => errors.push(format!("{}: {err}", src.display())),
                    }
                }
            }
        }

        let renamed = created.len() as u64;
        let mut final_progress = OperationProgress {
            phase: OperationPhase::Completed,
            copy_workers: None,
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
            names.reserved = moved;
            let (copy_res, plan) = self.run(
                &slow,
                Some(&dest),
                &cancel,
                conflict_mode,
                cb.clone(),
                names,
            );
            cancelled = copy_res.cancelled;
            // Nunca remova a origem se a fila não concluiu todo o inventário.
            let progress = &copy_res.final_progress;
            let copy_ok = copy_res.errors.is_empty()
                && progress.errors == 0
                && progress.completed_files == progress.total_files
                && progress.completed_directories == progress.total_directories
                && progress.completed_bytes == progress.total_bytes
                && !copy_res.cancelled;
            errors.extend(copy_res.errors);
            final_progress = copy_res.final_progress;
            final_progress.completed_files += renamed;
            final_progress.total_files += renamed;
            // A origem só some depois que a cópia chegou ao disco: com ela ainda no cache, faltar
            // energia ou tirar o pendrive logo depois perderia os dois lados.
            let flushed = copy_ok
                && flush_filesystem(&dest)
                    .map_err(|err| errors.push(format!("{}: {err}", dest.display())))
                    .is_ok();
            if flushed && let Some(plan) = plan {
                // Apaga só o que foi inventariado e copiado, conferindo cada arquivo com o inventário:
                // um arquivo criado ou alterado na origem durante a cópia fica (e a pasta dele também).
                let del_res = Self::delete_from_plan(
                    plan,
                    copy_res.created,
                    workers,
                    &cancel,
                    refresh_interval_seconds,
                    cb.clone(),
                );
                cancelled = del_res.cancelled;
                created.extend(del_res.created);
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
            created,
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled,
            errors,
            final_progress,
        }
    }
}

/// `Ok(None)` encaminha o item para o motor de cópia, que trata mesclas e outros volumes.
fn try_rename(
    source: &Path,
    destination: &Path,
    dest_dev: Option<u64>,
    conflict_mode: CopyConflictMode,
    names: &mut TransferNames,
) -> io::Result<Option<PathBuf>> {
    let meta = source_metadata(source)?;
    let mut target = names.target(source, meta.is_dir(), destination)?;
    match conflict_mode {
        CopyConflictMode::Replace => {
            if fs::symlink_metadata(&target).is_ok() || !names.reserved.insert(name_key(&target)) {
                return Ok(None);
            }
        }
        CopyConflictMode::Rename => {
            target = unique_path(&target, meta.is_dir(), &mut names.reserved);
        }
    }
    if volume_id(source, &meta) != dest_dev {
        return Ok(None);
    }
    match rename_noreplace(source, &target) {
        Ok(()) => Ok(Some(target)),
        Err(err) if err.kind() == io::ErrorKind::CrossesDevices => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_keeps_a_selected_source_that_was_already_in_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out");
        fs::create_dir(&dest).unwrap();
        let incoming = dir.path().join("item");
        let selected = dest.join("item");
        fs::write(&incoming, b"incoming").unwrap();
        fs::write(&selected, b"selected").unwrap();
        let result = FileOperationService::buffered(1, 1, 1).move_to::<fn(_)>(
            &[incoming, selected.clone()],
            &dest,
            CancelToken::new(),
            CopyConflictMode::Replace,
            None,
        );
        assert_eq!(result.final_progress.errors, 1);
        assert_eq!(fs::read(selected).unwrap(), b"selected");
        assert_eq!(fs::read(dest.join("item (2)")).unwrap(), b"incoming");
    }

    #[cfg(unix)]
    #[test]
    fn same_volume_move_rejects_a_link_in_any_destination_component() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("src");
        let outside = dir.path().join("outside");
        let link = dir.path().join("link");
        fs::create_dir_all(outside.join("child")).unwrap();
        fs::write(&source, b"data").unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        for dest in [link.clone(), link.join("child")] {
            let result = FileOperationService::buffered(1, 1, 1).move_to::<fn(_)>(
                std::slice::from_ref(&source),
                &dest,
                CancelToken::new(),
                CopyConflictMode::Rename,
                None,
            );
            assert_eq!(result.final_progress.errors, 1);
            assert_eq!(result.processed, 0);
            assert_eq!(fs::read(&source).unwrap(), b"data");
            assert!(!dest.join("src").exists());
        }
    }
}
