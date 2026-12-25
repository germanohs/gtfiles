//! Diálogos modais: mensagens, confirmações, nomes, conflitos de cópia, "Abrir com", 7-Zip e LUKS.
mod compress;
mod files;
mod open_with;

use eframe::egui;
use std::path::{Path, PathBuf};

use self::compress::Compress;
use self::open_with::OpenWith;
use super::app::GtApp;
use super::desktop::DialogPurpose;
use crate::app::state::TransferConflict;
use crate::fluent::*;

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
        undo_position: Option<usize>,
        as_root: bool,
    },
    Prompt {
        kind: PromptKind,
        value: String,
        error: Option<String>,
        focus: bool,
    },
    CopyConflict(TransferConflict),
    OpenWith(OpenWith),
    Compress(Compress),
    LuksPassword {
        device: PathBuf,
        label: String,
        pass: String,
    },
    PathInput {
        purpose: DialogPurpose,
        value: String,
    },
    ConfirmQuit,
}

impl Modal {
    pub fn open_with(ctx: &egui::Context, path: PathBuf) -> Self {
        Self::OpenWith(OpenWith::new(ctx, path))
    }

    pub fn new_folder() -> Self {
        Modal::Prompt {
            kind: PromptKind::NewFolder,
            value: t!("Nova pasta", "New folder").into(),
            error: None,
            focus: true,
        }
    }

    pub fn new_file() -> Self {
        Modal::Prompt {
            kind: PromptKind::NewFile,
            value: t!("Novo arquivo.txt", "New file.txt").into(),
            error: None,
            focus: true,
        }
    }

    pub fn compress(paths: Vec<PathBuf>) -> Self {
        Self::Compress(Compress::new(paths))
    }
}

impl GtApp {
    /// Diálogos no padrão ContentDialog do WinUI 3 (kit `fluent`): ação que confirma à esquerda,
    /// saída segura à direita; em ação destrutiva o botão padrão é a saída segura.
    pub fn show_modal(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        let keep = match &mut modal {
            Modal::Message { title, body, error } => message(ctx, title, body, *error),
            Modal::ConfirmDelete {
                paths,
                as_root,
                undo_position,
            } => self.confirm_delete(ctx, paths, *as_root, undo_position),
            Modal::Prompt {
                kind,
                value,
                error,
                focus,
            } => self.name_prompt(ctx, *kind, value, error, focus),
            Modal::CopyConflict(conflict) => self.copy_conflict(ctx, conflict),
            Modal::OpenWith(dialog) => self.show_open_with(ctx, dialog),
            Modal::Compress(form) => self.show_compress(ctx, form),
            Modal::LuksPassword {
                device,
                label,
                pass,
            } => self.luks_password(ctx, device, label, pass),
            Modal::PathInput { purpose, value } => self.path_input(ctx, purpose, value),
            Modal::ConfirmQuit => self.confirm_quit(ctx),
        };
        if keep && self.modal.is_none() {
            self.modal = Some(modal);
        }
    }

    // Cada diálogo devolve `true` enquanto deve continuar aberto.

    fn luks_password(
        &mut self,
        ctx: &egui::Context,
        device: &Path,
        label: &str,
        pass: &mut String,
    ) -> bool {
        let title = tf!("Desbloquear {label}", "Unlock {label}");
        let r = content_dialog(
            ctx,
            &title,
            Some(t!("Desbloquear", "Unlock")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| {
                ui.label(body(t!("Volume criptografado (LUKS). A senha vai direto para o udisks e nunca é gravada em disco.", "Encrypted volume (LUKS). The password goes straight to udisks and is never written to disk.")));
                let resp = text_field(
                    ui,
                    egui::TextEdit::singleline(pass)
                        .password(true)
                        .hint_text(t!("Senha", "Password"))
                        .desired_width(f32::INFINITY),
                );
                if !resp.has_focus() && pass.is_empty() {
                    resp.request_focus();
                }
            },
        );
        match r {
            Some(DialogResult::Primary) if !pass.is_empty() => {
                let pw = std::mem::take(pass);
                self.ctrl
                    .unlock_and_mount_luks(device.to_path_buf(), label.to_string(), pw);
                false
            }
            Some(DialogResult::Primary) | None => true,
            Some(_) => false,
        }
    }

    fn path_input(
        &mut self,
        ctx: &egui::Context,
        purpose: &DialogPurpose,
        value: &mut String,
    ) -> bool {
        let r = content_dialog(
            ctx,
            t!("Informe o caminho", "Enter the path"),
            Some(t!("Usar este caminho", "Use this path")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| {
                let hint = if matches!(purpose, DialogPurpose::DriveCredentials) {
                    ui.label(body(t!("Digite o caminho do arquivo JSON do Google. Não cole o conteúdo do arquivo.", "Enter the path to your Google JSON file. Do not paste the file contents.")));
                    t!("/caminho/para/cliente.json", "/path/to/client.json")
                } else {
                    ui.label(body(t!(
                        "Seletor de arquivos indisponível. Digite o caminho.",
                        "File picker unavailable. Enter the path."
                    )));
                    t!("/caminho/para/pasta", "/path/to/folder")
                };
                text_box(ui, value, hint, f32::INFINITY);
            },
        );
        match r {
            Some(DialogResult::Primary) if !value.trim().is_empty() => {
                let path = crate::core::paths::expand_user_path_with_home(
                    value,
                    &crate::platform::paths::home_dir(),
                );
                let purpose = purpose.clone();
                self.apply_dialog(purpose, path);
                false
            }
            Some(DialogResult::Primary) | None => true,
            Some(_) => false,
        }
    }

    fn confirm_quit(&mut self, ctx: &egui::Context) -> bool {
        let n = self.ctrl.state.active_operation_count() + usize::from(self.drive.busy());
        let r = content_dialog(
            ctx,
            t!(
                "Há operações em andamento",
                "There are operations in progress"
            ),
            Some(t!("Cancelar e sair", "Cancel and quit")),
            None,
            t!("Continuar trabalhando", "Keep working"),
            DialogResult::Close,
            |ui| {
                ui.label(body(tf!("{n} operação(ões) ainda em execução. Ao sair, elas serão canceladas e os arquivos temporários removidos.", "{n} operation(s) still running. If you quit, they will be canceled and the temporary files removed.")));
            },
        );
        match r {
            Some(DialogResult::Primary) => {
                self.ctrl.state.close_after_cancel = true;
                self.ctrl.state.cancel_all_operations();
                self.drive.cancel();
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}

fn message(ctx: &egui::Context, title: &str, text: &str, error: bool) -> bool {
    let r = content_dialog(
        ctx,
        title,
        None,
        None,
        t!("Fechar", "Close"),
        DialogResult::Close,
        |ui| {
            if error {
                info_bar(
                    ui,
                    Severity::Error,
                    t!("Ocorreu um problema", "Something went wrong"),
                    "",
                    false,
                );
            }
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    ui.label(body(text));
                });
        },
    );
    r.is_none()
}
