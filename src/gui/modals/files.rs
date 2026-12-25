//! Exclusão, nome novo e conflito de nomes ao copiar ou mover.
use eframe::egui;
use std::path::PathBuf;

use super::PromptKind;
use crate::app::file_operations::CopyConflictMode;
use crate::app::state::TransferConflict;
use crate::core::models::{folder_display_name, format_integer};
use crate::fluent::*;
use crate::gui::app::{GtApp, Transfer};

/// Lista de caminhos dentro de um diálogo (até 30, depois "… e mais N").
fn path_list(ui: &mut egui::Ui, items: impl Iterator<Item = impl Into<String>>, total: usize) {
    const LIST_MAX_H: f32 = 140.0;
    egui::ScrollArea::vertical()
        .max_height(LIST_MAX_H)
        .show(ui, |ui| {
            for it in items.take(30) {
                ui.label(caption(it.into()));
            }
            if total > 30 {
                ui.label(caption(tf!("… e mais {}", "… and {} more", total - 30)));
            }
        });
}

impl GtApp {
    pub(super) fn confirm_delete(
        &mut self,
        ctx: &egui::Context,
        paths: &mut Vec<PathBuf>,
        as_root: bool,
        undo_position: &mut Option<usize>,
    ) -> bool {
        let elev = crate::platform::elevation::elevation_label();
        let title = if as_root {
            tf!(
                "Excluir permanentemente como {elev}?",
                "Permanently delete as {elev}?"
            )
        } else {
            t!("Excluir permanentemente?", "Permanently delete?").to_string()
        };
        let what = if paths.len() == 1 {
            tf!(
                "“{}” será excluído definitivamente. Ele não vai para a lixeira e não pode ser recuperado.",
                "“{}” will be permanently deleted. It does not go to the trash and cannot be recovered.",
                folder_display_name(&paths[0])
            )
        } else {
            tf!(
                "{} itens serão excluídos definitivamente. Eles não vão para a lixeira e não podem ser recuperados.",
                "{} items will be permanently deleted. They do not go to the trash and cannot be recovered.",
                format_integer(paths.len() as u64)
            )
        };
        let total = paths.len();
        let r = content_dialog(
            ctx,
            &title,
            Some(t!("Excluir", "Delete")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Close,
            |ui| {
                ui.label(body(what));
                ui.label(caption(t!("Inventário completo antes de apagar; arquivos alterados depois do inventário, somente leitura ou links simbólicos são preservados.", "Full inventory before deleting; files changed after the inventory, read-only files and symbolic links are preserved.")));
                path_list(ui, paths.iter().map(|p| p.to_string_lossy()), total);
            },
        );
        match r {
            Some(DialogResult::Primary) => {
                let list = std::mem::take(paths);
                if as_root {
                    self.ctrl.start_root_delete(list);
                } else {
                    self.ctrl.start_delete(list);
                }
                self.show_ops_panel();
                self.clear_selection();
                false
            }
            Some(_) => {
                if let Some(position) = undo_position.take() {
                    self.undo.restore_copy(position, std::mem::take(paths));
                }
                false
            }
            None => true,
        }
    }

    /// Nome da pasta ou do arquivo novo.
    pub(super) fn name_prompt(
        &mut self,
        ctx: &egui::Context,
        kind: PromptKind,
        value: &mut String,
        error: &mut Option<String>,
        focus: &mut bool,
    ) -> bool {
        let (title, hint) = match kind {
            PromptKind::NewFolder => (
                t!("Nova pasta", "New folder"),
                t!("Nome da pasta", "Folder name"),
            ),
            PromptKind::NewFile => (
                t!("Novo arquivo vazio", "New empty file"),
                t!("Nome do arquivo", "File name"),
            ),
        };
        let r = content_dialog(
            ctx,
            title,
            Some(t!("Criar", "Create")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| {
                ui.label(body(t!("Nome", "Name")));
                let resp = text_box(ui, value, hint, f32::INFINITY);
                if std::mem::take(focus) {
                    crate::gui::controls::focus_and_select_all(&resp, value);
                }
                if let Some(e) = error {
                    ui.label(egui::RichText::new(e.as_str()).color(pal().critical));
                }
            },
        );
        match r {
            Some(DialogResult::Primary) => {
                let edit = crate::app::controller::EntryEdit::create(
                    &self.ctrl.state.active_tab().current_path,
                    value,
                    kind == PromptKind::NewFolder,
                );
                match edit.and_then(|edit| self.begin_edit(ctx, edit)) {
                    Ok(()) => false,
                    Err(e) => {
                        *error = Some(e);
                        true
                    }
                }
            }
            Some(_) => false,
            None => true,
        }
    }

    pub(super) fn copy_conflict(
        &mut self,
        ctx: &egui::Context,
        conflict: &mut TransferConflict,
    ) -> bool {
        let TransferConflict {
            paths,
            target,
            conflicts,
            as_root,
            kind,
        } = conflict;
        let moving = *kind == Transfer::Move;
        let title = if moving {
            t!(
                "Mover: itens com o mesmo nome",
                "Move: items with the same name"
            )
        } else {
            t!(
                "Copiar: itens com o mesmo nome",
                "Copy: items with the same name"
            )
        };
        let keep_both = if moving {
            t!("Manter os dois", "Keep both")
        } else {
            t!("Copiar com outro nome", "Copy with another name")
        };
        let msg = tf!(
            "Já existem {} item(ns) com o mesmo nome em {}.",
            "There are already {} item(s) with the same name in {}.",
            conflicts.len(),
            target.display()
        );
        let note = if moving {
            t!(
                "Substituir mescla as pastas e troca arquivos de mesmo nome; a origem só é apagada se tudo for copiado sem erro. Manter os dois move com um sufixo no nome.",
                "Replace merges the folders and overwrites files with the same name; the source is only deleted if everything is copied without errors. Keep both moves the items with a suffix in the name."
            )
        } else {
            t!(
                "Substituir mescla as pastas e troca arquivos de mesmo nome (os demais do destino são mantidos). Copiar com outro nome cria uma cópia separada com sufixo.",
                "Replace merges the folders and overwrites files with the same name (the others in the destination are kept). Copy with another name creates a separate copy with a suffix."
            )
        };
        let total = conflicts.len();
        let r = content_dialog(
            ctx,
            title,
            Some(keep_both),
            Some(t!("Substituir", "Replace")),
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| {
                ui.label(body(msg));
                path_list(ui, conflicts.iter(), total);
                ui.label(caption(note));
            },
        );
        let Some(choice) = r else {
            return true;
        };
        let mode = match choice {
            DialogResult::Primary => Some(CopyConflictMode::Rename),
            DialogResult::Secondary => Some(CopyConflictMode::Replace),
            DialogResult::Close => None,
        };
        if let Some(mode) = mode {
            let (pp, t) = (std::mem::take(paths), target.clone());
            self.start_transfer(pp, t, *kind, Some(mode), *as_root);
        }
        false
    }
}
