//! Exclusão, nome novo e conflito de nomes ao copiar ou mover.
use std::path::PathBuf;

use kit_rune::prelude::*;

use super::{Modal, PromptKind, dismiss, footer};
use crate::app::file_operations::CopyConflictMode;
use crate::app::state::TransferConflict;
use crate::core::models::{folder_display_name, format_integer};
use crate::gui::app::{GtApp, Transfer};

/// Lista de caminhos dentro de um diálogo (até 30, depois "… e mais N").
fn path_list(k: &Kit, items: impl Iterator<Item = String>, total: usize) -> El {
    let line = |shown: String| {
        text(shown)
            .font(k.ty.small)
            .color(k.c.text_muted)
            .wrap_anywhere()
    };
    col()
        .w_full()
        .gap(4.0)
        .children(items.take(30).map(line))
        .children((total > 30).then(|| line(tf!("… e mais {}", "… and {} more", total - 30))))
}

fn note(k: &Kit, shown: &str) -> El {
    text(shown).font(k.ty.small).color(k.c.text_muted).wrap()
}

pub(super) fn confirm_delete_dialog(
    k: &Kit,
    paths: &[PathBuf],
    as_root: bool,
    undo: bool,
) -> Dialog {
    let title = if undo {
        t!("Desfazer e excluir a cópia?", "Undo and delete the copy?").to_string()
    } else if as_root {
        let elev = crate::platform::elevation::elevation_label();
        tf!(
            "Excluir permanentemente como {elev}?",
            "Permanently delete as {elev}?"
        )
    } else {
        t!("Excluir permanentemente?", "Permanently delete?").to_string()
    };
    let what = if let [path] = paths {
        tf!(
            "“{}” será excluído definitivamente. Ele não vai para a lixeira e não pode ser recuperado.",
            "“{}” will be permanently deleted. It does not go to the trash and cannot be recovered.",
            folder_display_name(path)
        )
    } else {
        tf!(
            "{} itens serão excluídos definitivamente. Eles não vão para a lixeira e não podem ser recuperados.",
            "{} items will be permanently deleted. They do not go to the trash and cannot be recovered.",
            format_integer(paths.len() as u64)
        )
    };
    let shown = paths.iter().map(|p| p.to_string_lossy().into_owned());
    Dialog::alert("modal", title)
        .description(what)
        .width(520.0)
        .fit()
        .body_padded(true)
        .body_scrollable(true)
        .child(note(k, if undo {
            t!(
                "Confira os caminhos abaixo. Se o GT Files detectar uma alteração posterior à cópia, ele interromperá a exclusão antes de começar.",
                "Check the paths below. If GT Files detects changes made after copying, it will stop before deleting anything."
            )
        } else {
            t!(
                "O GT Files faz um inventário antes de apagar e preserva links simbólicos e arquivos alterados depois do inventário.",
                "GT Files scans first and preserves symbolic links and files changed after the scan."
            )
        }))
        .child(path_list(k, shown, paths.len()))
        .footer(footer([
            dismiss(k, t!("Cancelar", "Cancel")),
            destructive(k, t!("Excluir", "Delete"))
                .on_press(|s: &mut GtApp| s.delete_confirmed())
                .build(k)
                .key("confirm"),
        ]))
}

pub(super) fn copy_conflict(k: &Kit, conflict: &TransferConflict) -> Dialog {
    let moving = conflict.kind == Transfer::Move;
    let (title, keep_both, detail) = if moving {
        (
            t!(
                "Mover: itens com o mesmo nome",
                "Move: items with the same name"
            ),
            t!("Manter os dois", "Keep both"),
            t!(
                "Substituir mescla as pastas e troca arquivos de mesmo nome; a origem só é apagada se tudo for copiado sem erro. Manter os dois move com um sufixo no nome.",
                "Replace merges the folders and overwrites files with the same name; the source is only deleted if everything is copied without errors. Keep both moves the items with a suffix in the name."
            ),
        )
    } else {
        (
            t!(
                "Copiar: itens com o mesmo nome",
                "Copy: items with the same name"
            ),
            t!("Copiar com outro nome", "Copy with another name"),
            t!(
                "Substituir mescla as pastas e troca arquivos de mesmo nome (os demais do destino são mantidos). Copiar com outro nome cria uma cópia separada com sufixo.",
                "Replace merges the folders and overwrites files with the same name (the others in the destination are kept). Copy with another name creates a separate copy with a suffix."
            ),
        )
    };
    let names = conflict.conflicts.iter().map(|name| name.to_string());
    Dialog::alert("modal", title)
        .description(tf!(
            "Já existem {} item(ns) com o mesmo nome em {}.",
            "There are already {} item(s) with the same name in {}.",
            conflict.conflicts.len(),
            conflict.target.display()
        ))
        .width(560.0)
        .fit()
        .body_padded(true)
        .body_scrollable(true)
        .child(path_list(k, names, conflict.conflicts.len()))
        .child(note(k, detail))
        .footer(footer([
            dismiss(k, t!("Cancelar", "Cancel")),
            Button::new(t!("Substituir", "Replace"))
                .on_press(|s: &mut GtApp| s.resolve_conflict(CopyConflictMode::Replace))
                .build(k)
                .key("replace"),
            primary(k, keep_both)
                .on_press(|s: &mut GtApp| s.resolve_conflict(CopyConflictMode::Rename))
                .build(k)
                .key("confirm")
                // O Enter faz a cópia pedida, sem trocar nenhum arquivo.
                .autofocus(),
        ]))
}

impl GtApp {
    fn delete_confirmed(&mut self) {
        let Some(Modal::ConfirmDelete {
            paths,
            as_root,
            undo_position,
        }) = self.modal.take()
        else {
            return;
        };
        if as_root {
            self.ctrl.start_root_delete(paths);
        } else {
            let parents = undo_position.map(|_| self.tree_parents(&paths));
            let operation = if let Some((_, completed)) = undo_position {
                self.ctrl.undo_copy(paths, completed)
            } else {
                self.ctrl.start_delete(paths)
            };
            if let (Some(id), Some(parents)) = (operation, parents) {
                self.refresh_tree_after(id, parents);
            }
        }
        self.show_ops_panel();
        self.clear_selection();
        self.focus = Some("list");
    }

    fn resolve_conflict(&mut self, mode: CopyConflictMode) {
        let Some(Modal::CopyConflict(conflict)) = self.modal.take() else {
            return;
        };
        self.focus = Some("list");
        self.start_transfer(
            conflict.paths,
            conflict.target,
            conflict.kind,
            Some(mode),
            conflict.as_root,
        );
    }

    /// Nome da pasta ou do arquivo novo.
    pub(super) fn name_prompt(&self, k: &Kit, kind: PromptKind, error: Option<&str>) -> Dialog {
        let (title, label) = match kind {
            PromptKind::NewFolder => (
                t!("Nova pasta", "New folder"),
                t!("Nome da pasta", "Folder name"),
            ),
            PromptKind::NewFile => (
                t!("Novo arquivo vazio", "New empty file"),
                t!("Nome do arquivo", "File name"),
            ),
        };
        let input = TextInput::new(&self.modal_text)
            .label(label)
            .invalid(error.is_some())
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.modal_text)
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.create_named())
            .build(k)
            .key("modal-text");
        Dialog::new("modal", title)
            .width(420.0)
            .fit()
            .body_padded(true)
            .child(
                Field::new()
                    .label(label)
                    .error_opt(error.map(str::to_owned))
                    .control(input)
                    .build(k),
            )
            .footer(footer([
                dismiss(k, t!("Cancelar", "Cancel")),
                primary(k, t!("Criar", "Create"))
                    .on_press(|s: &mut GtApp| s.create_named())
                    .build(k)
                    .key("confirm"),
            ]))
    }

    fn create_named(&mut self) {
        let Some(Modal::Prompt { kind, .. }) = self.modal else {
            return;
        };
        let edit = crate::app::controller::EntryEdit::create(
            &self.ctrl.state.active_tab().current_path,
            &self.modal_text.text,
            kind == PromptKind::NewFolder,
        );
        match edit.and_then(|edit| self.begin_edit(edit)) {
            Ok(()) => self.close_modal(),
            Err(err) => {
                self.modal = Some(Modal::Prompt {
                    kind,
                    error: Some(err),
                });
            }
        }
    }
}
