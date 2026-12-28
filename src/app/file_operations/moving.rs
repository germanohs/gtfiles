//! Renomeação no próprio volume e cópia seguida de exclusão nos demais casos.
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::validate::{probe_destination_path, source_metadata};
use super::{CopyConflictMode, FileOperationService, Operation, OperationLog, TransferNames};
use crate::core::operation_progress::{
    CancelToken, OperationPhase, OperationProgress, OperationResult, ProgressCallback,
};
use crate::core::paths::{
    normalize_lexical, normalize_roots, unique_path, validate_operation_paths,
};
use crate::platform::copier::rename_noreplace;
use crate::platform::fs_ops::{check_exact_path, flush_filesystem, volume_id};
use crate::platform::paths::name_key;

/// O que a renomeação resolveu e o que sobrou para a cópia.
#[derive(Default)]
struct Renames {
    created: Vec<(PathBuf, PathBuf)>,
    /// Itens de outro volume ou que precisam de mescla.
    slow: Vec<PathBuf>,
    /// A cópia dos itens restantes não pode substituir itens que já estão no destino
    /// nem os que acabaram de ser renomeados por esta operação.
    kept: HashSet<PathBuf>,
    errors: Vec<String>,
}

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
        let started = Instant::now();
        if let Err(error) = validate_operation_paths(paths, Some(destination)) {
            return OperationLog::start(cb, self.profile.refresh_interval_seconds)
                .reject(error, &cancel);
        }
        let dest = normalize_lexical(destination);
        let Renames {
            mut created,
            slow,
            kept,
            mut errors,
        } = rename_items(paths, &dest, conflict_mode, &mut names, &cancel);

        let renamed = created.len() as u64;
        let mut progress = OperationProgress::default();
        let mut cancelled = cancel.is_cancelled();
        if !slow.is_empty() && !cancelled {
            names.reserved = kept;
            let result = self.copy_then_delete(
                &slow,
                &dest,
                &cancel,
                conflict_mode,
                started,
                cb.clone(),
                names,
            );
            cancelled = result.cancelled;
            created.extend(result.created);
            errors.extend(result.errors);
            progress = result.final_progress;
        }

        progress.completed_files += renamed;
        progress.total_files += renamed;
        progress.phase = if cancelled {
            OperationPhase::Cancelled
        } else {
            OperationPhase::Completed
        };
        progress.elapsed = started.elapsed();
        progress.errors = progress.errors.max(errors.len() as u64);
        if !slow.is_empty() {
            let secs = progress.elapsed.as_secs_f64();
            if secs > 0.0 {
                progress.bytes_per_second = progress.completed_bytes as f64 / secs;
                progress.files_per_second = progress.completed_files as f64 / secs;
            }
        }
        if let Some(notify) = &cb {
            notify(progress.clone());
        }
        OperationResult {
            created,
            processed: progress.completed_files + progress.completed_directories,
            bytes: progress.completed_bytes,
            cancelled,
            errors,
            final_progress: progress,
        }
    }

    /// Copia e só então apaga as origens. Qualquer ocorrência na cópia mantém todas elas.
    #[allow(clippy::too_many_arguments)]
    fn copy_then_delete(
        &self,
        paths: &[PathBuf],
        dest: &Path,
        cancel: &CancelToken,
        conflict_mode: CopyConflictMode,
        started: Instant,
        cb: Option<ProgressCallback>,
        names: TransferNames,
    ) -> OperationResult {
        // O fim da etapa de cópia não encerra a movimentação: oculta o `Completed` intermediário
        // para a barra não saltar para 100% antes da sincronização e remoção das origens.
        let copy_cb: Option<ProgressCallback> = cb.as_ref().map(|notify| {
            let notify = Arc::clone(notify);
            Arc::new(move |p: OperationProgress| {
                if p.phase != OperationPhase::Completed {
                    notify(p);
                }
            }) as ProgressCallback
        });
        let (mut result, plan) = self.run(
            paths,
            Operation::Move(dest, names),
            cancel,
            conflict_mode,
            copy_cb,
        );
        // Um item que manteve a origem não foi movido: só a exclusão devolve os pares ao resultado.
        let copied = std::mem::take(&mut result.created);
        // Nunca remova a origem se a fila não concluiu todo o inventário.
        let progress = &result.final_progress;
        let copy_workers = progress.copy_workers;
        let complete = result.errors.is_empty()
            && progress.errors == 0
            && progress.completed_files == progress.total_files
            && progress.completed_directories == progress.total_directories
            && progress.completed_bytes == progress.total_bytes
            && !result.cancelled;
        // A origem só some depois que a cópia chegou ao disco: com ela ainda no cache, faltar
        // energia ou tirar o pendrive logo depois perderia os dois lados.
        let flushed = if complete {
            if let Some(notify) = &cb {
                let mut syncing = result.final_progress.clone();
                syncing.phase = OperationPhase::Syncing;
                syncing.in_flight_bytes = 0;
                syncing.bytes_per_second = 0.0;
                syncing.files_per_second = 0.0;
                syncing.elapsed = started.elapsed();
                syncing.current_file.clear();
                notify(syncing);
            }
            flush_filesystem(dest)
                .map_err(|err| result.errors.push(format!("{}: {err}", dest.display())))
                .is_ok()
        } else {
            false
        };
        if flushed && let Some(plan) = plan {
            let del_cb: Option<ProgressCallback> = cb.as_ref().map(|notify| {
                let notify = Arc::clone(notify);
                Arc::new(move |mut p: OperationProgress| {
                    if p.phase != OperationPhase::Completed {
                        p.copy_workers = copy_workers;
                        notify(p);
                    }
                }) as ProgressCallback
            });
            // Apaga só o que foi inventariado e copiado, conferindo cada arquivo com o inventário:
            // um arquivo criado ou alterado na origem durante a cópia fica (e a pasta dele também).
            let deleted = Self::delete_from_plan(
                plan,
                copied,
                self.profile.workers,
                cancel,
                self.profile.refresh_interval_seconds,
                started,
                del_cb,
            );
            result.cancelled = deleted.cancelled;
            result.created = deleted.created;
            result.errors.extend(
                deleted
                    .errors
                    .into_iter()
                    .map(|e| tf!("(origem não removida) {e}", "(source not removed) {e}")),
            );
            result.final_progress.errors += deleted.final_progress.errors;
        } else if !result.cancelled {
            result.errors.push(t!("A cópia teve ocorrências: as origens foram mantidas intactas (nada foi apagado).", "The copy had issues: the sources were kept intact (nothing was deleted).").to_string());
        }
        result
    }
}

/// Renomeia no próprio volume tudo o que tiver o nome livre no destino.
fn rename_items(
    paths: &[PathBuf],
    dest: &Path,
    conflict_mode: CopyConflictMode,
    names: &mut TransferNames,
    cancel: &CancelToken,
) -> Renames {
    let mut renames = Renames::default();
    let dest_meta = check_exact_path(dest)
        .and_then(|_| probe_destination_path(dest, true))
        .and_then(|meta| meta.ok_or_else(|| io::ErrorKind::NotFound.into()));
    let dest_dev = match dest_meta {
        Ok(meta) => volume_id(dest, &meta),
        Err(err) => {
            renames.errors.push(format!("{}: {err}", dest.display()));
            return renames;
        }
    };
    for src in normalize_roots(paths) {
        if cancel.is_cancelled() {
            break;
        }
        if src.parent() == Some(dest) {
            renames.kept.insert(name_key(&src));
            renames.errors.push(tf!(
                "{}: O item já está na pasta de destino.",
                "{}: The item is already in the destination folder.",
                src.display()
            ));
            continue;
        }
        match try_rename(&src, dest, dest_dev, conflict_mode, names) {
            Ok(Some(target)) => {
                renames.kept.insert(name_key(&target));
                renames.created.push((src, target));
            }
            Ok(None) => renames.slow.push(src),
            Err(err) => renames.errors.push(format!("{}: {err}", src.display())),
        }
    }
    renames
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
