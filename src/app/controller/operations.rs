//! Cópia, movimentação e exclusão em segundo plano, com ou sem elevação.
use std::path::PathBuf;
use std::sync::Arc;

use super::{EventSender, ExplorerController};
use crate::app::file_operations::{
    CopyConflictMode, FileOperationService, PermissionChange, PermissionTarget,
};
use crate::app::history::{Context, Kind};
use crate::app::state::{
    OperationKind, OperationTask, Transfer, TransferChange, TransferConflict, UiEvent,
};
use crate::core::models::{folder_display_name, format_integer};
use crate::core::operation_progress::{CancelToken, OperationProgress, OperationResult};
use crate::core::settings::OperationProfile;
use crate::platform::elevation::{run_root_copy, run_root_delete, run_root_move};

type Progress = Box<dyn Fn(OperationProgress) + Send + Sync>;

impl TransferChange {
    fn from_result(
        kind: OperationKind,
        result: &mut OperationResult,
        completed: jiff::Timestamp,
    ) -> Option<Self> {
        if result.created.is_empty() {
            return None;
        }
        // Prepara a confirmação e agrupa a volta no executor da operação, fora da UI.
        let items = std::mem::take(&mut result.created);
        match kind {
            OperationKind::Copy => Some(Self::Copied {
                paths: items.into_iter().map(|(_, to)| to).collect(),
                completed,
            }),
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
    fn history_kind(&self) -> Kind {
        match self {
            Self::Copy(..) => Kind::Copy,
            Self::Move(..) => Kind::Move,
            Self::Delete => Kind::Delete,
        }
    }

    fn into_target(self) -> Option<PathBuf> {
        match self {
            Self::Copy(dest, _) | Self::Move(dest, _) => Some(dest),
            Self::Delete => None,
        }
    }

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

    /// Tipo da tarefa, título no painel e aviso enquanto a senha não chega.
    fn elevated_labels(&self, count: usize, elev: &str) -> (OperationKind, String, String) {
        match self {
            Self::Copy(dest, _) => (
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
            Self::Move(dest, _) => (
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
            Self::Delete => (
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
        }
    }

    fn elevated_status(&self, done: bool, count: usize, elev: &str) -> String {
        match (self, done) {
            (Self::Copy(..), true) => tf!(
                "{count} item(ns) copiado(s) como {elev}.",
                "{count} item(s) copied as {elev}."
            ),
            (Self::Move(..), true) => tf!(
                "{count} item(ns) movido(s) como {elev}.",
                "{count} item(s) moved as {elev}."
            ),
            (Self::Delete, true) => tf!(
                "{count} item(ns) excluído(s) como {elev}.",
                "{count} item(s) deleted as {elev}."
            ),
            (Self::Copy(..), false) => tf!(
                "Cópia como {elev} não concluída.",
                "Copy as {elev} not completed."
            ),
            (Self::Move(..), false) => tf!(
                "Mover como {elev} não concluído.",
                "Move as {elev} not completed."
            ),
            (Self::Delete, false) => tf!(
                "Exclusão como {elev} não concluída.",
                "Delete as {elev} not completed."
            ),
        }
    }
}

impl ExplorerController {
    pub(super) fn push_task(
        &mut self,
        kind: OperationKind,
        summary: String,
        cancel: Option<CancelToken>,
        run: impl FnOnce(u64, EventSender, OperationProfile) -> UiEvent + Send + 'static,
    ) -> Option<(u64, OperationProfile)> {
        let id = self.state.alloc_operation_id();
        let deleting = matches!(kind, OperationKind::Delete | OperationKind::RootDelete);
        let profile = self.state.settings.get_operation_profile(deleting);
        let name = match kind {
            OperationKind::Copy => "gt-copy",
            OperationKind::Move => "gt-move",
            OperationKind::Delete => "gt-delete",
            OperationKind::Permissions => "gt-permissions",
            OperationKind::RootCopy => "gt-root-copy",
            OperationKind::RootMove => "gt-root-move",
            OperationKind::RootDelete => "gt-root-delete",
            OperationKind::ArchiveCompress | OperationKind::ArchiveExtract => "gt-7zip",
        };
        if !self.background(name, move |tx| run(id, tx, profile)) {
            return None;
        }
        self.state.operations.push(OperationTask {
            id,
            kind,
            summary,
            profile,
            cancel,
            finished_at: None,
            progress: None,
            simple_percent: None,
            status_text: String::new(),
            is_running: true,
            cancelled: false,
            error_count: 0,
            error_samples: Vec::new(),
        });
        // Lista da sessão limitada (as em execução nunca são descartadas).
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
            self.start_operation(paths, action, None)
        }
    }

    /// Um inventário e um registro de desfazer, inclusive em uma busca com várias pastas.
    pub fn start_duplicate(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        let first = paths.first()?;
        let count = format_integer(paths.len() as u64);
        let summary = if paths.len() == 1 {
            tf!("Duplicar {}", "Duplicate {}", folder_display_name(first))
        } else {
            tf!("Duplicar {count} itens", "Duplicate {count} items")
        };
        let ticket = self.history_ticket(Kind::Duplicate);
        self.run_local(
            OperationKind::Copy,
            summary,
            count,
            move |id, service, cancel, progress| {
                let mut result = service.duplicate(&paths, cancel, progress.into());
                let completed = jiff::Timestamp::now();
                if let Some(ticket) = ticket {
                    ticket.finish(paths, None, &result);
                }
                let change =
                    TransferChange::from_result(OperationKind::Copy, &mut result, completed);
                UiEvent::OperationFinished {
                    version: id,
                    result,
                    change,
                }
            },
        )
    }

    pub fn start_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_operation(paths, FileAction::Delete, None)
    }

    pub fn undo_copy(&mut self, paths: Vec<PathBuf>, completed: jiff::Timestamp) -> Option<u64> {
        self.start_operation(paths, FileAction::Delete, Some(completed))
    }

    fn start_operation(
        &mut self,
        mut paths: Vec<PathBuf>,
        action: FileAction,
        undo_since: Option<jiff::Timestamp>,
    ) -> Option<u64> {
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
        let context = if undo_since.is_some() {
            Context::Undo
        } else {
            Context::Regular
        };
        let ticket = self
            .history_ticket(action.history_kind())
            .map(|t| t.context(context));
        self.run_local(
            kind,
            summary,
            count,
            move |id, service, cancel, progress| {
                if let Some(event) = action.check_destination(&mut paths, id, false) {
                    // Um conflito ainda espera uma decisão. Só o erro encerra a operação.
                    if let Some(ticket) = ticket
                        && let UiEvent::TransferBlocked {
                            reason: Err(error), ..
                        } = &event
                    {
                        ticket.finish_simple(paths, action.into_target(), Some(error), false);
                    }
                    return event;
                }
                let mut result = match &action {
                    FileAction::Copy(dest, mode) => service.copy_to(
                        &paths,
                        dest,
                        cancel,
                        mode.unwrap_or(CopyConflictMode::Rename),
                        Some(progress),
                    ),
                    FileAction::Move(dest, mode) => service.move_to(
                        &paths,
                        dest,
                        cancel,
                        mode.unwrap_or(CopyConflictMode::Rename),
                        Some(progress),
                    ),
                    FileAction::Delete => match undo_since {
                        Some(completed) => {
                            service.undo_copy(&paths, completed, cancel, progress.into())
                        }
                        None => service.delete_items(&paths, cancel, Some(progress)),
                    },
                };
                let completed = jiff::Timestamp::now();
                if let Some(ticket) = ticket {
                    ticket.finish(paths, action.into_target(), &result);
                }
                let change = TransferChange::from_result(kind, &mut result, completed);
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
        let ticket = self.history_ticket(Kind::Move);
        self.run_local(
            OperationKind::Move,
            summary,
            count,
            move |id, service, cancel, progress| {
                let result = service.move_back(&items, &destination, cancel, Some(progress));
                if let Some(ticket) = ticket {
                    let paths = items.into_iter().map(|(_, current)| current).collect();
                    ticket
                        .context(Context::Undo)
                        .finish(paths, Some(destination), &result);
                }
                // A volta não registra outra movimentação na pilha.
                UiEvent::OperationFinished {
                    version: id,
                    result,
                    change: None,
                }
            },
        )
    }

    pub fn start_permissions(
        &mut self,
        targets: Arc<Vec<PermissionTarget>>,
        change: PermissionChange,
    ) -> Option<u64> {
        let first = targets.first()?;
        let count = format_integer(targets.len() as u64);
        let summary = if targets.len() == 1 {
            tf!(
                "Permissões de {}",
                "Permissions for {}",
                folder_display_name(&first.path)
            )
        } else {
            tf!(
                "Permissões de {count} itens",
                "Permissions for {count} items"
            )
        };
        let ticket = self.history_ticket(Kind::Permissions);
        self.run_local(
            OperationKind::Permissions,
            summary,
            count,
            move |id, service, cancel, progress| {
                let result =
                    service.change_permissions(&targets, change, &cancel, Some(progress.into()));
                if let Some(ticket) = ticket {
                    let paths = targets.iter().map(|t| t.path.clone()).collect();
                    ticket.finish(paths, None, &result);
                }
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
        run: impl FnOnce(u64, FileOperationService, CancelToken, Progress) -> UiEvent + Send + 'static,
    ) -> Option<u64> {
        let continuous_write = self.state.settings.continuous_write;
        let cancel = CancelToken::new();
        let (id, profile) = self.push_task(
            kind,
            summary,
            Some(cancel.clone()),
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
            OperationKind::Permissions => {
                t!("Alterando permissões…", "Changing permissions…").into()
            }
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

    pub fn start_root_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_elevated(paths, FileAction::Delete)
    }

    fn start_elevated(&mut self, mut paths: Vec<PathBuf>, action: FileAction) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let count = paths.len();
        let elev = crate::platform::elevation::elevation_label();
        let (kind, summary, waiting) = action.elevated_labels(count, elev);
        let ticket = self
            .history_ticket(action.history_kind())
            .map(|t| t.context(Context::Admin));
        self.state.status = waiting;
        self.push_task(kind, summary, None, move |id, _, _| {
            if let Some(event) = action.check_destination(&mut paths, id, true) {
                // Um conflito ainda espera uma decisão. Só o erro encerra a operação.
                if let Some(ticket) = ticket
                    && let UiEvent::TransferBlocked {
                        reason: Err(error), ..
                    } = &event
                {
                    ticket.finish_simple(paths, action.into_target(), Some(error), false);
                }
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
            let status = action.elevated_status(result.is_ok(), count, elev);
            if let Some(ticket) = ticket {
                ticket.finish_simple(
                    paths,
                    action.into_target(),
                    result.as_ref().err().map(String::as_str),
                    false,
                );
            }
            UiEvent::RootOperationFinished {
                id,
                status,
                refresh: result.is_ok(),
                dialog_error: result.err(),
            }
        })
        .map(|(id, _)| id)
    }

    pub fn cancel_operation(&mut self, id: u64) {
        self.state.cancel_operation(id);
        self.state.status = if self
            .state
            .operations
            .iter()
            .any(|op| op.id == id && op.kind == OperationKind::Permissions)
        {
            t!(
                "Cancelando. As permissões já aplicadas serão mantidas.",
                "Canceling. Changes already applied will be kept."
            )
        } else {
            t!(
                "Cancelando operação e limpando temporários…",
                "Canceling the operation and cleaning up temporary files…"
            )
        }
        .to_string();
    }
}
