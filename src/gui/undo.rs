//! Histórico de alterações confirmadas. O motor informa os destinos publicados.
//! Nenhuma pasta precisa ser listada para descobrir o que uma operação criou.
use eframe::egui;
use std::path::PathBuf;

use super::app::{GtApp, ToastKind};
use super::background::Request;
use super::modals::{Modal, PromptKind};
use crate::app::controller::EntryEdit;
use crate::app::state::TransferChange;

enum UndoAction {
    Edit(EntryEdit),
    Transfer(TransferChange),
}

struct PendingEdit {
    edit: EntryEdit,
    result: Request<()>,
    // Ao falhar, a ação volta à posição anterior, abaixo das cópias concluídas nesse intervalo.
    undo_position: Option<usize>,
    tab: u64,
    folder: PathBuf,
}

impl PendingEdit {
    fn label(&self) -> String {
        let name = self
            .edit
            .target()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        match self.edit {
            EntryEdit::Rename { .. } => tf!("renomear “{name}”", "rename “{name}”"),
            EntryEdit::Folder(_) => tf!("criar a pasta “{name}”", "create the folder “{name}”"),
            EntryEdit::File(_) => tf!("criar o arquivo “{name}”", "create the file “{name}”"),
        }
    }
}

#[derive(Default)]
pub struct UndoStack {
    actions: Vec<UndoAction>,
    pending: Option<PendingEdit>,
}

impl UndoStack {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    fn insert(&mut self, position: usize, action: UndoAction) {
        self.actions
            .insert(position.min(self.actions.len()), action);
        if self.actions.len() > 100 {
            self.actions.remove(0);
            if let Some(edit) = &mut self.pending
                && let Some(pos) = &mut edit.undo_position
            {
                *pos = pos.saturating_sub(1);
            }
        }
    }

    pub(super) fn record_transfer(&mut self, change: TransferChange) {
        self.insert(self.actions.len(), UndoAction::Transfer(change));
    }

    pub(super) fn restore_copy(&mut self, position: usize, paths: Vec<PathBuf>) {
        self.insert(
            position,
            UndoAction::Transfer(TransferChange::Copied(paths)),
        );
    }
}

impl GtApp {
    pub(super) fn begin_edit(
        &mut self,
        ctx: &egui::Context,
        edit: EntryEdit,
    ) -> Result<(), String> {
        if self.undo.busy() {
            return Err(t!(
                "Aguarde a edição em andamento.",
                "Wait for the current edit to finish."
            )
            .into());
        }
        if !edit.unchanged() {
            self.run_edit(ctx, edit, None);
        }
        Ok(())
    }

    fn run_edit(&mut self, ctx: &egui::Context, edit: EntryEdit, undo_position: Option<usize>) {
        let action = edit.clone();
        let tab = self.ctrl.state.active_tab();
        self.undo.pending = Some(PendingEdit {
            edit,
            result: Request::start(ctx, move || {
                if undo_position.is_some() {
                    action.revert()
                } else {
                    action.apply()
                }
            }),
            undo_position,
            tab: tab.id,
            folder: tab.current_path.clone(),
        });
        ctx.request_repaint();
    }

    pub(super) fn poll_edit(&mut self) {
        let Some(task) = &mut self.undo.pending else {
            return;
        };
        let Some(result) = task.result.take_result() else {
            return;
        };
        let task = self.undo.pending.take().unwrap();
        let tab = self.ctrl.state.active_tab();
        let same_view = tab.id == task.tab && tab.current_path == task.folder;
        if let Some(position) = task.undo_position {
            return self.finish_undo(task, position, result, same_view);
        }
        if let Err(err) = result {
            return self.edit_failed(&task.edit, err, same_view);
        }
        let status = task.edit.status();
        if matches!(task.edit, EntryEdit::Rename { .. }) {
            self.toast(
                tf!(
                    "{status} ({} desfaz)",
                    "{status} ({} undoes it)",
                    shortcut!("Z")
                ),
                ToastKind::Success,
            );
        }
        if same_view {
            self.clear_selection();
            self.reselect = vec![task.edit.target().to_owned()];
            self.ctrl.reload();
            self.ctrl.state.status = status;
        }
        self.undo
            .insert(self.undo.actions.len(), UndoAction::Edit(task.edit));
    }

    fn finish_undo(
        &mut self,
        task: PendingEdit,
        position: usize,
        result: Result<(), String>,
        same_view: bool,
    ) {
        let label = task.label();
        match result {
            Ok(()) => {
                self.toast(
                    tf!("Desfeito: {label}", "Undone: {label}"),
                    ToastKind::Success,
                );
                if same_view {
                    self.reload_keep_selection();
                }
            }
            Err(err) => {
                self.undo.insert(position, UndoAction::Edit(task.edit));
                self.toast(
                    tf!(
                        "Não foi possível desfazer {label}: {err}",
                        "Could not undo {label}: {err}"
                    ),
                    ToastKind::Error,
                );
            }
        }
    }

    /// Reabre o diálogo com o nome digitado, se ainda estiver na mesma pasta.
    fn edit_failed(&mut self, edit: &EntryEdit, err: String, same_view: bool) {
        if same_view && self.modal.is_none() && !matches!(edit, EntryEdit::Rename { .. }) {
            self.modal = Some(Modal::Prompt {
                kind: if matches!(edit, EntryEdit::Folder(_)) {
                    PromptKind::NewFolder
                } else {
                    PromptKind::NewFile
                },
                value: edit
                    .target()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                error: Some(err),
                focus: true,
            });
        } else {
            self.toast(err, ToastKind::Error);
        }
    }

    pub(super) fn undo_last(&mut self, ctx: &egui::Context) {
        if self.undo.busy() {
            self.toast(
                t!(
                    "Aguarde a edição em andamento.",
                    "Wait for the current edit to finish."
                ),
                ToastKind::Info,
            );
            return;
        }
        let Some(action) = self.undo.actions.pop() else {
            self.toast(
                t!("Nada para desfazer.", "Nothing to undo."),
                ToastKind::Info,
            );
            return;
        };
        let position = self.undo.actions.len();
        match action {
            UndoAction::Edit(edit) => self.run_edit(ctx, edit, Some(position)),
            UndoAction::Transfer(TransferChange::Copied(paths)) => {
                self.modal = Some(Modal::ConfirmDelete {
                    paths,
                    as_root: false,
                    undo_position: Some(position),
                });
            }
            UndoAction::Transfer(TransferChange::Moved(groups)) => {
                for (origin, items) in groups {
                    if self.ctrl.start_move_back(items, origin).is_none() {
                        self.toast(self.ctrl.state.status.clone(), ToastKind::Error);
                    }
                }
                self.show_ops_panel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_deletion_keeps_newer_actions_above_the_copy() {
        let mut history = UndoStack::default();
        history.record_transfer(TransferChange::Copied(vec!["B".into()]));
        history.restore_copy(0, vec!["A".into()]);
        for expected in ["B", "A"] {
            let Some(UndoAction::Transfer(TransferChange::Copied(paths))) = history.actions.pop()
            else {
                panic!()
            };
            assert_eq!(paths, [PathBuf::from(expected)]);
        }
    }
}
