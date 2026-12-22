use super::{EventSender, ExplorerController};
use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::app::export::{export_directory_tree, export_items};
use crate::app::file_operations::{
    CopyConflictMode, FileOperationService, run_root_copy, run_root_delete, run_root_move,
};
use crate::app::state::{
    OperationKind, OperationTask, Transfer, TransferChange, TransferConflict, UiEvent,
};
use crate::core::models::{folder_display_name, format_integer};
use crate::core::operation_progress::{CancelToken, OperationProgress, OperationResult};
use crate::core::settings::OperationProfile;
use jiff::Timestamp;
use std::path::PathBuf;

type Progress = Box<dyn Fn(OperationProgress) + Send + Sync>;

impl TransferChange {
    fn from_result(kind: OperationKind, result: &mut OperationResult) -> Option<Self> {
        if result.created.is_empty() {
            return None;
        }
        // Prepara a confirmação e agrupa a volta no executor da operação, fora da UI.
        let items = std::mem::take(&mut result.created);
        match kind {
            OperationKind::Copy => {
                Some(Self::Copied(items.into_iter().map(|(_, to)| to).collect()))
            }
            OperationKind::Move => {
                let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
                for (from, to) in items {
                    if let Some(parent) = from.parent() {
                        groups
                            .entry(parent.to_path_buf())
                            .or_default()
                            .push((from, to));
                    }
                }
                (!groups.is_empty()).then_some(Self::Moved(groups))
            }
            _ => None,
        }
    }
}

enum FileAction {
    Copy(PathBuf, Option<CopyConflictMode>),
    Move(PathBuf, Option<CopyConflictMode>),
    Delete,
}

impl FileAction {
    /// Sem decisão prévia, verifica o destino na própria thread da operação.
    /// Só um conflito ou erro exige uma nova passagem pela interface.
    fn check_destination(
        &self,
        paths: &mut Vec<PathBuf>,
        id: u64,
        as_root: bool,
    ) -> Option<UiEvent> {
        let (target, kind) = match self {
            Self::Copy(path, None) => (path, Transfer::Copy),
            Self::Move(path, None) => (path, Transfer::Move),
            _ => return None,
        };
        let reason = if target.is_dir() {
            let conflicts = crate::core::paths::detect_paste_conflicts(paths, target);
            if conflicts.is_empty() {
                return None;
            }
            Ok(TransferConflict {
                paths: std::mem::take(paths),
                target: target.clone(),
                kind,
                as_root,
                conflicts,
            })
        } else {
            Err(tf!(
                "Destino inválido: {}",
                "Invalid destination: {}",
                target.display()
            ))
        };
        Some(UiEvent::TransferBlocked { id, reason })
    }

    fn destination(&self) -> Option<PathBuf> {
        match self {
            Self::Copy(path, _) | Self::Move(path, _) => Some(path.clone()),
            Self::Delete => None,
        }
    }
}

impl ExplorerController {
    fn push_task(
        &mut self,
        kind: OperationKind,
        summary: String,
        cancel: Option<CancelToken>,
        destination: Option<PathBuf>,
        run: impl FnOnce(u64, EventSender, OperationProfile) -> UiEvent + Send + 'static,
    ) -> Option<(u64, OperationProfile)> {
        let id = self.state.alloc_operation_id();
        let deleting = matches!(kind, OperationKind::Delete | OperationKind::RootDelete);
        let profile = self.state.settings.get_operation_profile(deleting);
        let name = match kind {
            OperationKind::Copy => "gt-copy",
            OperationKind::Move => "gt-move",
            OperationKind::Delete => "gt-delete",
            OperationKind::RootCopy => "gt-root-copy",
            OperationKind::RootMove => "gt-root-move",
            OperationKind::RootDelete => "gt-root-delete",
            OperationKind::ArchiveCompress | OperationKind::ArchiveExtract => "gt-7zip",
        };
        let started_at = Timestamp::now();
        if !self.background(name, move |tx| run(id, tx, profile)) {
            return None;
        }
        self.state.operations.push(OperationTask {
            id,
            kind,
            summary,
            profile,
            cancel,
            started_at,
            finished_at: None,
            progress: None,
            simple_percent: None,
            status_text: String::new(),
            is_running: true,
            error_count: 0,
            error_samples: Vec::new(),
            destination,
        });
        // Histórico de operações limitado (as em execução nunca são descartadas).
        let finished = self
            .state
            .operations
            .iter()
            .filter(|t| !t.is_running)
            .count();
        if finished > 50 {
            let mut drop_n = finished - 50;
            self.state.operations.retain(|t| {
                if !t.is_running && drop_n > 0 {
                    drop_n -= 1;
                    false
                } else {
                    true
                }
            });
        }
        Some((id, profile))
    }

    /// Sem escolha explícita, devolve os conflitos à interface antes de escrever.
    pub fn request_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        target: PathBuf,
        kind: Transfer,
        mode: Option<CopyConflictMode>,
        as_root: bool,
    ) -> Option<u64> {
        let action = match kind {
            Transfer::Copy => FileAction::Copy(target, mode),
            Transfer::Move => FileAction::Move(target, mode),
        };
        if as_root {
            self.start_elevated(paths, action)
        } else {
            self.start_operation(paths, action)
        }
    }

    pub fn start_copy(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_operation(paths, FileAction::Copy(destination, Some(mode)))
    }

    pub fn start_move(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_operation(paths, FileAction::Move(destination, Some(mode)))
    }

    pub fn start_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_operation(paths, FileAction::Delete)
    }

    fn start_operation(&mut self, mut paths: Vec<PathBuf>, action: FileAction) -> Option<u64> {
        let first = paths.first()?;
        let count = format_integer(paths.len() as u64);
        let (kind, summary) = match &action {
            FileAction::Copy(dest, _) => (
                OperationKind::Copy,
                tf!(
                    "Copiar {count} item(ns) → {}",
                    "Copy {count} item(s) → {}",
                    folder_display_name(dest)
                ),
            ),
            FileAction::Move(dest, _) => (
                OperationKind::Move,
                tf!(
                    "Mover {count} item(ns) → {}",
                    "Move {count} item(s) → {}",
                    folder_display_name(dest)
                ),
            ),
            FileAction::Delete => (
                OperationKind::Delete,
                if paths.len() == 1 {
                    tf!("Excluir {}", "Delete {}", folder_display_name(first))
                } else {
                    tf!("Excluir {count} itens", "Delete {count} items")
                },
            ),
        };
        self.run_local(
            kind,
            summary,
            count,
            action.destination(),
            move |id, service, cancel, progress| {
                if let Some(event) = action.check_destination(&mut paths, id, false) {
                    return event;
                }
                let mut result = match action {
                    FileAction::Copy(dest, mode) => service.copy_to(
                        &paths,
                        &dest,
                        cancel,
                        mode.unwrap_or(CopyConflictMode::Rename),
                        Some(progress),
                    ),
                    FileAction::Move(dest, mode) => service.move_to(
                        &paths,
                        &dest,
                        cancel,
                        mode.unwrap_or(CopyConflictMode::Rename),
                        Some(progress),
                    ),
                    FileAction::Delete => service.delete_items(&paths, cancel, Some(progress)),
                };
                let change = TransferChange::from_result(kind, &mut result);
                UiEvent::OperationFinished {
                    version: id,
                    result,
                    change,
                }
            },
        )
    }

    pub fn start_move_back(
        &mut self,
        items: Vec<(PathBuf, PathBuf)>,
        destination: PathBuf,
    ) -> Option<u64> {
        if items.is_empty() {
            return None;
        }
        let count = format_integer(items.len() as u64);
        let summary = tf!(
            "Devolver {count} item(ns) → {}",
            "Return {count} item(s) → {}",
            folder_display_name(&destination)
        );
        self.run_local(
            OperationKind::Move,
            summary,
            count,
            Some(destination.clone()),
            move |id, service, cancel, progress| {
                let result = service.move_back(&items, &destination, cancel, Some(progress));
                // A volta não registra outra movimentação na pilha.
                UiEvent::OperationFinished {
                    version: id,
                    result,
                    change: None,
                }
            },
        )
    }

    fn run_local(
        &mut self,
        kind: OperationKind,
        summary: String,
        count: String,
        destination: Option<PathBuf>,
        run: impl FnOnce(u64, FileOperationService, CancelToken, Progress) -> UiEvent + Send + 'static,
    ) -> Option<u64> {
        let continuous_write = self.state.settings.continuous_write;
        let cancel = CancelToken::new();
        let (id, profile) = self.push_task(
            kind,
            summary,
            Some(cancel.clone()),
            destination,
            move |id, tx, profile| {
                let service = FileOperationService {
                    profile,
                    continuous_write,
                };
                let progress = Box::new(move |progress| {
                    let _ = tx.send(UiEvent::OperationProgress {
                        version: id,
                        progress,
                    });
                });
                run(id, service, cancel, progress)
            },
        )?;
        self.state.status = match kind {
            OperationKind::Move => tf!("Movendo {count} item(ns)…", "Moving {count} item(s)…"),
            OperationKind::Delete => tf!(
                "Excluindo {count} item(ns) ({} scanners / {} workers)…",
                "Deleting {count} item(s) ({} scanners / {} workers)…",
                profile.scanners,
                profile.workers
            ),
            _ => tf!(
                "Copiando {count} item(ns) ({} scanners / {} workers)…",
                "Copying {count} item(s) ({} scanners / {} workers)…",
                profile.scanners,
                profile.workers
            ),
        };
        Some(id)
    }

    pub fn start_root_copy(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_elevated(paths, FileAction::Copy(destination, Some(mode)))
    }

    pub fn start_root_move(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_elevated(paths, FileAction::Move(destination, Some(mode)))
    }

    pub fn start_root_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_elevated(paths, FileAction::Delete)
    }

    fn start_elevated(&mut self, mut paths: Vec<PathBuf>, action: FileAction) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let count = paths.len();
        let elev = crate::platform::elevation::elevation_label();
        let (kind, summary, waiting) = match &action {
            FileAction::Copy(dest, _) => (
                OperationKind::RootCopy,
                tf!(
                    "Copiar como {elev}: {count} item(ns) → {}",
                    "Copy as {elev}: {count} item(s) → {}",
                    folder_display_name(dest)
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para copiar…",
                    "Waiting for authentication ({elev}) to copy…"
                ),
            ),
            FileAction::Move(dest, _) => (
                OperationKind::RootMove,
                tf!(
                    "Mover como {elev}: {count} item(ns) → {}",
                    "Move as {elev}: {count} item(s) → {}",
                    folder_display_name(dest)
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para mover…",
                    "Waiting for authentication ({elev}) to move…"
                ),
            ),
            FileAction::Delete => (
                OperationKind::RootDelete,
                tf!(
                    "Excluir como {elev}: {count} item(ns)",
                    "Delete as {elev}: {count} item(s)"
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para excluir…",
                    "Waiting for authentication ({elev}) to delete…"
                ),
            ),
        };
        self.state.status = waiting;
        self.push_task(
            kind,
            summary,
            None,
            action.destination(),
            move |id, _, _| {
                if let Some(event) = action.check_destination(&mut paths, id, true) {
                    return event;
                }
                let result = match &action {
                    FileAction::Copy(dest, mode) => {
                        run_root_copy(&paths, dest, mode.unwrap_or(CopyConflictMode::Rename))
                    }
                    FileAction::Move(dest, mode) => {
                        run_root_move(&paths, dest, mode.unwrap_or(CopyConflictMode::Rename))
                    }
                    FileAction::Delete => run_root_delete(&paths),
                };
                let status = match (action, result.is_ok()) {
                    (FileAction::Copy(..), true) => tf!(
                        "{count} item(ns) copiado(s) como {elev}.",
                        "{count} item(s) copied as {elev}."
                    ),
                    (FileAction::Move(..), true) => tf!(
                        "{count} item(ns) movido(s) como {elev}.",
                        "{count} item(s) moved as {elev}."
                    ),
                    (FileAction::Delete, true) => tf!(
                        "{count} item(ns) excluído(s) como {elev}.",
                        "{count} item(s) deleted as {elev}."
                    ),
                    (FileAction::Copy(..), false) => tf!(
                        "Cópia como {elev} não concluída.",
                        "Copy as {elev} not completed."
                    ),
                    (FileAction::Move(..), false) => tf!(
                        "Mover como {elev} não concluído.",
                        "Move as {elev} not completed."
                    ),
                    (FileAction::Delete, false) => tf!(
                        "Exclusão como {elev} não concluída.",
                        "Delete as {elev} not completed."
                    ),
                };
                UiEvent::RootOperationFinished {
                    id,
                    status,
                    refresh: result.is_ok(),
                    dialog_error: result.err(),
                }
            },
        )
        .map(|(id, _)| id)
    }

    pub fn cancel_operation(&mut self, id: u64) {
        self.state.cancel_operation(id);
        self.state.status = t!(
            "Cancelando operação e limpando temporários…",
            "Canceling the operation and cleaning up temporary files…"
        )
        .to_string();
    }

    pub fn start_archive(
        &mut self,
        action: ArchiveAction,
        paths: Vec<PathBuf>,
        options: CompressionOptions,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let (label, kind) = match action {
            ArchiveAction::Compress => (
                t!("Compactando com 7-Zip", "Compressing with 7-Zip"),
                OperationKind::ArchiveCompress,
            ),
            ArchiveAction::ExtractHere => (
                t!("Extraindo aqui com 7-Zip", "Extracting here with 7-Zip"),
                OperationKind::ArchiveExtract,
            ),
            ArchiveAction::ExtractToFolder => (
                t!(
                    "Extraindo para pasta com 7-Zip",
                    "Extracting to folder with 7-Zip"
                ),
                OperationKind::ArchiveExtract,
            ),
        };
        let cancel = CancelToken::new();
        let summary = if paths.len() == 1 {
            format!("{label}: {}", folder_display_name(&paths[0]))
        } else {
            tf!("{label}: {} itens", "{label}: {} items", paths.len())
        };
        self.state.status = format!("{label}…");
        self.push_task(
            kind,
            summary,
            Some(cancel.clone()),
            None,
            move |id, tx, _| {
                let job_res = match action {
                    ArchiveAction::Compress => {
                        SevenZipIntegration::prepare_compression(&paths, None, &options)
                    }
                    ArchiveAction::ExtractHere | ArchiveAction::ExtractToFolder => {
                        SevenZipIntegration::prepare_extraction(
                            &paths[0],
                            action == ArchiveAction::ExtractToFolder,
                            None,
                            options.password.as_deref(),
                        )
                    }
                };
                match job_res {
                    Err(err) => UiEvent::ArchiveFinished {
                        id,
                        status: tf!("Erro 7-Zip: {err}", "7-Zip error: {err}"),
                        dialog_error: Some(err.to_string()),
                    },
                    Ok(job) => {
                        let result = job.run(
                            &cancel,
                            Some(move |pct| {
                                let _ = tx.send(UiEvent::ArchiveProgress {
                                    id,
                                    percent: pct,
                                    label: format!("{label} ({pct}%)"),
                                });
                            }),
                        );
                        // Cancelado (255) ou erro fatal (2+): o arquivo novo ficaria incompleto. O
                        // destino não existia antes (nome livre ou recusado em `prepare_compression`).
                        if action == ArchiveAction::Compress
                            && matches!(result, Ok(code) if code >= 2)
                        {
                            let _ = std::fs::remove_file(&job.destination);
                        }
                        match result {
                            Ok(0) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!(
                                    "7-Zip concluído: {}",
                                    "7-Zip finished: {}",
                                    job.destination.display()
                                ),
                                dialog_error: None,
                            },
                            Ok(255) => UiEvent::ArchiveFinished {
                                id,
                                status: t!(
                                    "Operação 7-Zip cancelada.",
                                    "7-Zip operation canceled."
                                )
                                .to_string(),
                                dialog_error: None,
                            },
                            Ok(code) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!(
                                    "7-Zip terminou com código {code}.",
                                    "7-Zip exited with code {code}."
                                ),
                                dialog_error: Some(tf!(
                                    "O 7-Zip retornou o código de erro {code}.",
                                    "7-Zip returned error code {code}."
                                )),
                            },
                            Err(err) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!(
                                    "Erro ao executar 7-Zip: {err}",
                                    "Error running 7-Zip: {err}"
                                ),
                                dialog_error: Some(err.to_string()),
                            },
                        }
                    }
                }
            },
        )
        .map(|(id, _)| id)
    }

    pub fn export_search_results_async(&mut self, output_file: PathBuf, include_lines: bool) {
        // A navegação pode continuar durante a exportação sem copiar nomes e prévias.
        let items = self.state.all_items.clone();
        let visible = self.state.visible.clone();
        self.state.status = t!("Exportando resultados…", "Exporting results…").to_string();
        self.background("gt-export-results", move |_| {
            let rows = visible.iter().filter_map(|&i| items.get(i));
            match export_items(&output_file, rows, include_lines) {
                Ok(()) => UiEvent::SearchResultsExported {
                    status: tf!(
                        "Resultados exportados para {}",
                        "Results exported to {}",
                        output_file.display()
                    ),
                    error: None,
                },
                Err(err) => UiEvent::SearchResultsExported {
                    status: tf!("Falha ao exportar: {err}", "Export failed: {err}"),
                    error: Some(err.to_string()),
                },
            }
        });
    }

    pub fn export_directory_tree_async(&mut self, target_dir: PathBuf, output_file: PathBuf) {
        self.state.status = t!(
            "Exportando lista de pastas e subpastas…",
            "Exporting the list of folders and subfolders…"
        )
        .to_string();
        let show_hidden = self.state.show_hidden;
        self.background("gt-export-tree", move |_| {
            match export_directory_tree(&target_dir, &output_file, show_hidden) {
                Ok(stats) => UiEvent::DirectoryTreeExported {
                    status: tf!(
                        "Lista exportada: {} pastas · {} arquivos em {}",
                        "List exported: {} folders · {} files to {}",
                        format_integer(stats.folders),
                        format_integer(stats.files),
                        output_file.display()
                    ),
                    dialog_error: None,
                },
                Err(err) => UiEvent::DirectoryTreeExported {
                    status: t!(
                        "Falha ao exportar lista de pastas.",
                        "Failed to export the folder list."
                    )
                    .to_string(),
                    dialog_error: Some(err.to_string()),
                },
            }
        });
    }
}
