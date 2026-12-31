//! Diálogos modais: mensagens, confirmações, nomes, conflitos de cópia, "Abrir com", 7-Zip e LUKS.
mod compress;
mod files;
mod open_with;

use std::path::{Path, PathBuf};

use kit_rune::prelude::*;

pub(super) use self::compress::Compress;
use self::files::confirm_delete_dialog;
pub(super) use self::open_with::OpenWith;
use super::app::GtApp;
use super::desktop::DialogPurpose;
use crate::app::history::Erase;
use crate::app::state::TransferConflict;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    NewFolder,
    NewFile,
}

pub enum Modal {
    Message {
        title: String,
        body: String,
        error: bool,
    },
    ConfirmDelete {
        paths: Vec<PathBuf>,
        undo_position: Option<(usize, jiff::Timestamp)>,
        as_root: bool,
    },
    /// O nome digitado fica em `GtApp::modal_text`.
    Prompt {
        kind: PromptKind,
        error: Option<String>,
    },
    CopyConflict(TransferConflict),
    OpenWith(OpenWith),
    Compress(Compress),
    /// A senha digitada fica em `GtApp::modal_text`.
    LuksPassword {
        device: PathBuf,
        label: String,
    },
    /// O caminho digitado fica em `GtApp::modal_text`.
    PathInput {
        purpose: DialogPurpose,
    },
    EraseHistory(Erase),
    ConfirmQuit,
}

/// Botões de um diálogo, com o de sair primeiro.
fn footer(buttons: impl IntoIterator<Item = El>) -> El {
    row().gap(8.0).flex_wrap().justify_end().children(buttons)
}

/// Botão que fecha o diálogo sem fazer nada.
fn dismiss(k: &Kit, label: &str) -> El {
    Button::new(label)
        .on_press(|s: &mut GtApp| s.close_modal())
        .build(k)
        .key("dismiss")
}

impl GtApp {
    /// Abre um diálogo com um campo já preenchido e selecionado até o byte `select`.
    fn open_text_modal(&mut self, modal: Modal, value: &str, select: usize) {
        self.modal_text = TextEdit::new(value);
        self.modal_text.set_selection(0, select);
        self.modal = Some(modal);
        self.focus = Some("modal-text");
    }

    pub(super) fn open_prompt(&mut self, kind: PromptKind) {
        let value = match kind {
            PromptKind::NewFolder => t!("Nova pasta", "New folder"),
            PromptKind::NewFile => t!("Novo arquivo.txt", "New file.txt"),
        };
        self.open_text_modal(Modal::Prompt { kind, error: None }, value, value.len());
    }

    /// O nome não foi aceito: o diálogo volta com ele e o motivo.
    pub(super) fn reopen_prompt(&mut self, kind: PromptKind, name: &str, error: String) {
        let error = Some(error);
        self.open_text_modal(Modal::Prompt { kind, error }, name, name.len());
    }

    pub(super) fn open_path_input(&mut self, purpose: DialogPurpose, start: &Path) {
        let value = start.to_string_lossy();
        self.open_text_modal(Modal::PathInput { purpose }, &value, value.len());
    }

    pub(super) fn open_luks_password(&mut self, device: PathBuf, label: String) {
        self.open_text_modal(Modal::LuksPassword { device, label }, "", 0);
        self.modal_text.set_secure(true);
    }

    /// Fecha o diálogo pela saída segura. Uma cópia que ia ser desfeita volta para a pilha.
    pub(super) fn close_modal(&mut self) {
        if let Some(Modal::ConfirmDelete {
            paths,
            undo_position: Some(position),
            ..
        }) = self.modal.take()
        {
            self.undo.restore_copy(position, paths);
        }
        // A senha digitada não fica na memória do app.
        self.modal_text = TextEdit::default();
        self.focus = Some("list");
    }

    pub(super) fn show_modal(&self, k: &Kit, layer: &mut Vec<El>) {
        let Some(modal) = &self.modal else {
            return;
        };
        let shown = match modal {
            Modal::Message { title, body, error } => message(k, title, body, *error),
            Modal::ConfirmDelete {
                paths,
                as_root,
                undo_position,
            } => confirm_delete_dialog(k, paths, *as_root, undo_position.is_some()),
            Modal::Prompt { kind, error } => self.name_prompt(k, *kind, error.as_deref()),
            Modal::CopyConflict(conflict) => files::copy_conflict(k, conflict),
            Modal::OpenWith(form) => self.open_with_modal(k, form, layer),
            Modal::Compress(form) => self.compress_modal(k, form, layer),
            Modal::LuksPassword { label, .. } => self.luks_password(k, label),
            Modal::PathInput { .. } => self.path_input(k),
            Modal::EraseHistory(what) => erase_history_dialog(k, *what),
            Modal::ConfirmQuit => self.confirm_quit(k),
        };
        // O segundo clique de um clique duplo que abriu o diálogo cai fora dele.
        let shown = shown
            .open(true)
            .click_outside(false)
            .on_close(|s: &mut GtApp| s.close_modal());
        dialog(shown, k, layer);
    }

    fn luks_password(&self, k: &Kit, label: &str) -> Dialog {
        let password = TextInput::new(&self.modal_text)
            .label(t!("Senha", "Password"))
            .secure()
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.modal_text)
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.unlock_luks())
            .build(k)
            .key("modal-text");
        Dialog::new("modal", tf!("Desbloquear {label}", "Unlock {label}"))
            .description(t!(
                "Volume criptografado (LUKS). A senha vai direto para o udisks e nunca é gravada em disco.",
                "Encrypted volume (LUKS). The password goes straight to udisks and is never written to disk."
            ))
            .width(440.0)
            .fit()
            .body_padded(true)
            .child(
                Field::new()
                    .label(t!("Senha", "Password"))
                    .control(password)
                    .build(k),
            )
            .footer(footer([
                dismiss(k, t!("Cancelar", "Cancel")),
                primary(k, t!("Desbloquear", "Unlock"))
                    .disabled(self.modal_text.text.is_empty())
                    .on_press(|s: &mut GtApp| s.unlock_luks())
                    .build(k)
                    .key("confirm"),
            ]))
    }

    fn unlock_luks(&mut self) {
        if self.modal_text.text.is_empty() {
            return;
        }
        if let Some(Modal::LuksPassword { device, label }) = self.modal.take() {
            let password = self.modal_text.text.to_string();
            self.close_modal();
            self.ctrl.unlock_and_mount_luks(device, label, password);
        }
    }

    fn path_input(&self, k: &Kit) -> Dialog {
        let label = t!("Caminho", "Path");
        let input = TextInput::new(&self.modal_text)
            .label(label)
            .placeholder(t!("/caminho/para/pasta", "/path/to/folder"))
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.modal_text)
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.use_typed_path())
            .build(k)
            .key("modal-text");
        Dialog::new("modal", t!("Informe o caminho", "Enter the path"))
            .description(t!(
                "Seletor de arquivos indisponível. Digite o caminho.",
                "File picker unavailable. Enter the path."
            ))
            .width(520.0)
            .fit()
            .body_padded(true)
            .child(Field::new().label(label).control(input).build(k))
            .footer(footer([
                dismiss(k, t!("Cancelar", "Cancel")),
                primary(k, t!("Usar este caminho", "Use this path"))
                    .disabled(self.modal_text.text.trim().is_empty())
                    .on_press(|s: &mut GtApp| s.use_typed_path())
                    .build(k)
                    .key("confirm"),
            ]))
    }

    fn use_typed_path(&mut self) {
        let typed = self.modal_text.text.to_string();
        if typed.trim().is_empty() {
            return;
        }
        if let Some(Modal::PathInput { purpose }) = self.modal.take() {
            self.close_modal();
            let home = crate::platform::paths::home_dir();
            let path = crate::core::paths::expand_user_path_with_home(&typed, &home);
            self.apply_dialog(purpose, path);
        }
    }

    fn confirm_quit(&self, k: &Kit) -> Dialog {
        let n = self.ctrl.state.active_operation_count();
        let must_wait = self
            .ctrl
            .state
            .operations
            .iter()
            .any(|task| task.is_running && task.cancel.is_none());
        let message = if must_wait {
            t!("Há tarefas que não permitem cancelamento. O GT Files vai cancelar as demais e aguardar o fim dessas tarefas antes de sair.",
               "Some tasks cannot be canceled. GT Files will cancel the others and wait for these tasks to finish before quitting.").into()
        } else {
            tf!(
                "{n} operação(ões) ainda em execução. O GT Files vai pedir o cancelamento e aguardar a limpeza dos arquivos temporários.",
                "{n} operation(s) still running. GT Files will request cancellation and wait for temporary file cleanup."
            )
        };
        Dialog::alert(
            "modal",
            t!(
                "Há operações em andamento",
                "There are operations in progress"
            ),
        )
        .description(message)
        .width(460.0)
        .fit()
        .footer(footer([
            dismiss(k, t!("Continuar trabalhando", "Keep working")),
            destructive(
                k,
                if must_wait {
                    t!("Aguardar e sair", "Wait and quit")
                } else {
                    t!("Cancelar e sair", "Cancel and quit")
                },
            )
            .on_press(|s: &mut GtApp| {
                s.close_modal();
                s.ctrl.state.close_after_cancel = true;
                s.ctrl.state.cancel_all_operations();
            })
            .build(k)
            .key("confirm"),
        ]))
    }
}

fn erase_history_dialog(k: &Kit, what: Erase) -> Dialog {
    let (title, description, action) = match what {
        Erase::Through(_) => (
            t!("Limpar todo o histórico?", "Clear all history?"),
            t!(
                "Todos os registros salvos deste perfil serão apagados, inclusive os que os filtros ocultam. Seus arquivos e a lista da sessão serão mantidos.",
                "All saved records in this profile will be deleted, including those hidden by filters. Your files and session list will be kept."
            ),
            t!("Limpar histórico", "Clear history"),
        ),
        Erase::One(_) => (
            t!("Remover este registro?", "Remove this record?"),
            t!(
                "Somente o registro será apagado. Os arquivos e a operação original serão mantidos.",
                "Only the record will be deleted. Your files and the original operation will be kept."
            ),
            t!("Remover registro", "Remove record"),
        ),
    };
    Dialog::alert("modal", title)
        .description(description)
        .width(480.0)
        .fit()
        .footer(footer([
            dismiss(k, t!("Cancelar", "Cancel")),
            destructive(k, action)
                .on_press(move |s: &mut GtApp| s.erase_history(what))
                .build(k)
                .key("confirm"),
        ]))
}

fn message(k: &Kit, title: &str, body: &str, error: bool) -> Dialog {
    let ink = if error { k.c.danger.fg } else { k.c.text_base };
    Dialog::alert("modal", title)
        .width(520.0)
        .fit()
        .body_padded(true)
        .body_scrollable(true)
        .child(text(body).font(k.ty.body).color(ink).wrap_anywhere())
        .footer(footer([dismiss(k, t!("Fechar", "Close"))]))
}
