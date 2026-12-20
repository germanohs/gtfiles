//! Diálogos modais: mensagens, confirmações, nomes, conflitos de cópia, "Abrir com", 7-Zip e LUKS.
use std::path::PathBuf;

use eframe::egui;

use super::app::{GtApp, ToastKind, Transfer};
use super::background::Request;
use super::desktop::DialogPurpose;
use crate::app::archive::{ArchiveAction, CompressionFormat, CompressionOptions};
use crate::app::file_operations::CopyConflictMode;
use crate::app::state::TransferConflict;
use crate::core::models::{folder_display_name, format_integer};
use crate::fluent::*;
use crate::platform::types::InstalledApp;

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
    OpenWith {
        path: PathBuf,
        apps: Request<Vec<InstalledApp>>,
        filter: String,
        visible: Vec<usize>,
    },
    Compress {
        paths: Vec<PathBuf>,
        format: CompressionFormat,
        level: u8,
        name: String,
        password: String,
        encrypt_headers: bool,
    },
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
        let file = path.clone();
        let apps = Request::start(ctx, move || {
            Ok(crate::platform::desktop::list_apps_for_file(&file))
        });
        Self::OpenWith {
            path,
            apps,
            filter: String::new(),
            visible: Vec::new(),
        }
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
        let name = if paths.len() == 1 {
            folder_display_name(&paths[0])
        } else {
            paths
                .first()
                .and_then(|p| p.parent())
                .map(folder_display_name)
                .unwrap_or_else(|| t!("Arquivo", "File").into())
        };
        Modal::Compress {
            paths,
            format: CompressionFormat::SevenZ,
            level: 5,
            name,
            password: String::new(),
            encrypt_headers: false,
        }
    }
}

const FIELD_W: f32 = 340.0;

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
    /// Diálogos no padrão ContentDialog do WinUI 3 (kit `fluent`): ação que confirma à esquerda,
    /// saída segura à direita; em ação destrutiva o botão padrão é a saída segura.
    pub fn show_modal(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else {
            return;
        };
        let mut keep = true;
        match &mut modal {
            Modal::Message {
                title,
                body: text,
                error,
            } => {
                let r = content_dialog(
                    ctx,
                    title,
                    None,
                    None,
                    t!("Fechar", "Close"),
                    DialogResult::Close,
                    |ui| {
                        if *error {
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
                                ui.label(body(text.as_str()));
                            });
                    },
                );
                keep = r.is_none();
            }
            Modal::ConfirmDelete {
                paths,
                as_root,
                undo_position,
            } => {
                let elev = crate::platform::elevation::elevation_label();
                let title = if *as_root {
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
                        if *as_root {
                            self.ctrl.start_root_delete(list);
                        } else {
                            self.ctrl.start_delete(list);
                        }
                        self.show_ops_panel();
                        self.clear_selection();
                        keep = false;
                    }
                    Some(_) => {
                        if let Some(position) = undo_position.take() {
                            self.undo.restore_copy(position, std::mem::take(paths));
                        }
                        keep = false;
                    }
                    None => {}
                }
            }
            Modal::Prompt {
                kind,
                value,
                error,
                focus,
            } => {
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
                            super::controls::focus_and_select_all(&resp, value);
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
                            *kind == PromptKind::NewFolder,
                        );
                        match edit.and_then(|edit| self.begin_edit(ctx, edit)) {
                            Ok(()) => keep = false,
                            Err(e) => *error = Some(e),
                        }
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::CopyConflict(TransferConflict {
                paths,
                target,
                conflicts,
                as_root,
                kind,
            }) => {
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
                if let Some(choice) = r {
                    let mode = match choice {
                        DialogResult::Primary => Some(CopyConflictMode::Rename),
                        DialogResult::Secondary => Some(CopyConflictMode::Replace),
                        DialogResult::Close => None,
                    };
                    if let Some(mode) = mode {
                        let (pp, t) = (std::mem::take(paths), target.clone());
                        self.start_transfer(pp, t, *kind, Some(mode), *as_root);
                    }
                    keep = false;
                }
            }
            Modal::OpenWith {
                path,
                apps,
                filter,
                visible,
            } => {
                let title = tf!(
                    "Abrir “{}” com…",
                    "Open “{}” with…",
                    folder_display_name(path)
                );
                let mut launch: Option<InstalledApp> = None;
                let r = content_dialog(
                    ctx,
                    &title,
                    None,
                    Some(t!("Diálogo do sistema", "System dialog")),
                    t!("Fechar", "Close"),
                    DialogResult::Close,
                    |ui| {
                        let changed = search_box(
                            ui,
                            filter,
                            t!("Filtrar aplicativos", "Filter applications"),
                            f32::INFINITY,
                        )
                        .changed();
                        let received = apps.poll();
                        let apps = match apps {
                            Request::Done(Ok(list)) => list,
                            Request::Done(Err(error)) => {
                                info_bar(
                                    ui,
                                    Severity::Error,
                                    t!(
                                        "Não foi possível listar aplicativos",
                                        "Could not list applications"
                                    ),
                                    error,
                                    false,
                                );
                                return;
                            }
                            _ => {
                                ui.label(body(t!(
                                    "Carregando aplicativos…",
                                    "Loading applications…"
                                )));
                                return;
                            }
                        };
                        if received || changed {
                            visible.clear();
                            let query = filter.to_lowercase();
                            visible.extend((0..apps.len()).filter(|&i| {
                                query.is_empty() || apps[i].name.to_lowercase().contains(&query)
                            }));
                        }
                        if visible.is_empty() {
                            ui.label(body(t!(
                                "Nenhum aplicativo encontrado.",
                                "No applications found."
                            )));
                        }
                        egui::ScrollArea::vertical().max_height(300.0).show_rows(
                            ui,
                            LIST_ITEM_H,
                            visible.len(),
                            |ui, range| {
                                for &i in &visible[range] {
                                    let app = &apps[i];
                                    let resp =
                                        list_item(ui, false, Some(icon::APP_WINDOW), &app.name);
                                    let resp = match &app.description {
                                        Some(d) => tooltip(resp, d),
                                        None => resp,
                                    };
                                    if resp.clicked() {
                                        launch = Some(app.clone());
                                    }
                                }
                            },
                        );
                    },
                );
                if let Some(app) = launch {
                    if let Err(e) = crate::platform::desktop::launch_app_with_file(&app, path) {
                        self.toast(
                            tf!(
                                "Falha ao abrir com {}: {e}",
                                "Failed to open with {}: {e}",
                                app.name
                            ),
                            ToastKind::Error,
                        );
                    }
                    keep = false;
                }
                match r {
                    Some(DialogResult::Secondary) => {
                        let _ = crate::platform::desktop::open_with_system_dialog(path);
                        keep = false;
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::Compress {
                paths,
                format,
                level,
                name,
                password,
                encrypt_headers,
            } => {
                let count = paths.len();
                let r = content_dialog(
                    ctx,
                    t!("Compactar com 7-Zip", "Compress with 7-Zip"),
                    Some(t!("Compactar", "Compress")),
                    None,
                    t!("Cancelar", "Cancel"),
                    DialogResult::Primary,
                    |ui| {
                        ui.label(body(t!("Nome do arquivo", "File name")));
                        text_box(ui, name, t!("Nome", "Name"), f32::INFINITY);
                        ui.horizontal_wrapped(|ui| {
                            ui.vertical(|ui| {
                                ui.label(body(t!("Formato", "Format")));
                                let fmts = [
                                    CompressionFormat::SevenZ,
                                    CompressionFormat::Zip,
                                    CompressionFormat::Tar,
                                    CompressionFormat::Gzip,
                                    CompressionFormat::Xz,
                                ];
                                let mut i = fmts.iter().position(|f| f == format).unwrap_or(0);
                                if combo_box(
                                    ui,
                                    "cmp-fmt",
                                    &mut i,
                                    &["7z", "zip", "tar", "gz", "xz"],
                                    120.0,
                                ) {
                                    *format = fmts[i];
                                }
                            });
                            ui.vertical(|ui| {
                                ui.label(body(t!("Nível", "Level")));
                                let lvls = [0u8, 1, 5, 7, 9];
                                let mut i = lvls.iter().position(|l| l == level).unwrap_or(2);
                                if combo_box(
                                    ui,
                                    "cmp-lvl",
                                    &mut i,
                                    &[
                                        t!("Armazenar", "Store"),
                                        t!("Rápido", "Fast"),
                                        "Normal",
                                        t!("Máximo", "Maximum"),
                                        "Ultra",
                                    ],
                                    160.0,
                                ) {
                                    *level = lvls[i];
                                }
                            });
                        });
                        let can_pw =
                            matches!(format, CompressionFormat::SevenZ | CompressionFormat::Zip);
                        ui.label(body(t!("Senha (opcional)", "Password (optional)")));
                        enabled_if(ui, can_pw, |ui| {
                            text_field(
                                ui,
                                egui::TextEdit::singleline(password)
                                    .password(true)
                                    .hint_text(t!("Senha", "Password"))
                                    .desired_width(FIELD_W),
                            )
                        });
                        if *format == CompressionFormat::SevenZ {
                            enabled_if(ui, !password.is_empty(), |ui| {
                                checkbox(
                                    ui,
                                    encrypt_headers,
                                    t!("Criptografar nomes dos arquivos", "Encrypt file names"),
                                )
                            });
                        }
                        ui.label(caption(tf!(
                            "{count} item(ns) · o 7-Zip usa todos os núcleos (-mmt=on)",
                            "{count} item(s) · 7-Zip uses all cores (-mmt=on)"
                        )));
                    },
                );
                match r {
                    Some(DialogResult::Primary) if !name.trim().is_empty() => {
                        let opts = CompressionOptions {
                            format: *format,
                            level: *level,
                            password: (!password.is_empty()).then(|| password.clone()),
                            encrypt_headers: *encrypt_headers,
                            archive_name: Some(name.trim().to_string()),
                        };
                        self.ctrl.start_archive(
                            ArchiveAction::Compress,
                            std::mem::take(paths),
                            opts,
                        );
                        self.show_ops_panel();
                        keep = false;
                    }
                    Some(DialogResult::Primary) => {}
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::LuksPassword {
                device,
                label,
                pass,
            } => {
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
                            .unlock_and_mount_luks(device.clone(), label.clone(), pw);
                        keep = false;
                    }
                    Some(DialogResult::Primary) => {}
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::PathInput { purpose, value } => {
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
                        keep = false;
                    }
                    Some(DialogResult::Primary) => {}
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::ConfirmQuit => {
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
                        keep = false;
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
        }
        if keep && self.modal.is_none() {
            self.modal = Some(modal);
        }
    }
}
