//! Diálogos modais: mensagens, confirmações, nomes, conflitos de cópia, "Abrir com", 7-Zip e LUKS.
use std::path::PathBuf;

use eframe::egui;

use super::app::{GtApp, ToastKind, Transfer};
use super::desktop::DialogPurpose;
use crate::fluent::*;
use crate::app::archive::{ArchiveAction, CompressionFormat, CompressionOptions};
use crate::app::file_operations::CopyConflictMode;
use crate::core::models::{folder_display_name, format_integer};
use crate::platform::types::InstalledApp;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    NewFolder,
    NewFile,
}

pub enum Modal {
    Message { title: String, body: String, error: bool },
    ConfirmDelete { paths: Vec<PathBuf>, as_root: bool },
    Prompt { kind: PromptKind, value: String, error: Option<String>, focus: bool },
    CopyConflict { paths: Vec<PathBuf>, target: PathBuf, conflicts: Vec<String>, as_root: bool, kind: Transfer },
    OpenWith { path: PathBuf, apps: Vec<InstalledApp>, filter: String },
    Compress {
        paths: Vec<PathBuf>,
        format: CompressionFormat,
        level: u8,
        name: String,
        password: String,
        encrypt_headers: bool,
    },
    LuksPassword { device: PathBuf, label: String, pass: String },
    PathInput { purpose: DialogPurpose, value: String },
    ConfirmQuit,
}

impl Modal {
    pub fn new_folder() -> Self {
        Modal::Prompt { kind: PromptKind::NewFolder, value: "Nova pasta".into(), error: None, focus: true }
    }
    pub fn new_file() -> Self {
        Modal::Prompt { kind: PromptKind::NewFile, value: "Novo arquivo.txt".into(), error: None, focus: true }
    }
    pub fn compress(paths: Vec<PathBuf>) -> Self {
        let name = if paths.len() == 1 {
            folder_display_name(&paths[0])
        } else {
            paths
                .first()
                .and_then(|p| p.parent())
                .map(folder_display_name)
                .unwrap_or_else(|| "Arquivo".into())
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
fn path_list(ui: &mut egui::Ui, items: &[String]) {
    const LIST_MAX_H: f32 = 140.0;
    egui::ScrollArea::vertical().max_height(LIST_MAX_H).show(ui, |ui| {
        for it in items.iter().take(30) {
            ui.label(caption(it));
        }
        if items.len() > 30 {
            ui.label(caption(format!("… e mais {}", items.len() - 30)));
        }
    });
}

impl GtApp {
    /// Diálogos no padrão ContentDialog do WinUI 3 (kit `fluent`): ação que confirma à esquerda,
    /// saída segura à direita; em ação destrutiva o botão padrão é a saída segura.
    pub fn show_modal(&mut self, ctx: &egui::Context) {
        let Some(mut modal) = self.modal.take() else { return };
        let mut keep = true;
        match &mut modal {
            Modal::Message { title, body: text, error } => {
                let r = content_dialog(ctx, title, None, None, "Fechar", DialogResult::Close, |ui| {
                    if *error {
                        info_bar(ui, Severity::Error, "Ocorreu um problema", "", false);
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        ui.label(body(text.as_str()));
                    });
                });
                keep = r.is_none();
            }
            Modal::ConfirmDelete { paths, as_root } => {
                let elev = crate::platform::elevation::elevation_label();
                let title = if *as_root { format!("Excluir permanentemente como {elev}?") } else { "Excluir permanentemente?".to_string() };
                let what = if paths.len() == 1 {
                    format!("“{}” será excluído definitivamente. Ele não vai para a lixeira e não pode ser recuperado.", folder_display_name(&paths[0]))
                } else {
                    format!("{} itens serão excluídos definitivamente. Eles não vão para a lixeira e não podem ser recuperados.", format_integer(paths.len() as u64))
                };
                let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                let r = content_dialog(ctx, &title, Some("Excluir"), None, "Cancelar", DialogResult::Close, |ui| {
                    ui.label(body(what));
                    ui.label(caption("Inventário completo antes de apagar; arquivos alterados depois do inventário, somente leitura ou links simbólicos são preservados."));
                    path_list(ui, &list);
                });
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
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::Prompt { kind, value, error, focus } => {
                let (title, hint) = match kind {
                    PromptKind::NewFolder => ("Nova pasta", "Nome da pasta"),
                    PromptKind::NewFile => ("Novo arquivo vazio", "Nome do arquivo"),
                };
                let r = content_dialog(ctx, title, Some("Criar"), None, "Cancelar", DialogResult::Primary, |ui| {
                    ui.label(body("Nome"));
                    let resp = text_box(ui, value, hint, f32::INFINITY);
                    if std::mem::take(focus) {
                        resp.request_focus();
                        // Seleciona o nome inteiro para digitar por cima.
                        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                            let len = value.chars().count();
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(len))));
                            state.store(ui.ctx(), resp.id);
                        }
                    }
                    if let Some(e) = error {
                        ui.label(egui::RichText::new(e.as_str()).color(pal().critical));
                    }
                });
                match r {
                    Some(DialogResult::Primary) => {
                        let res = match kind {
                            PromptKind::NewFolder => self.ctrl.create_folder(value),
                            PromptKind::NewFile => self.ctrl.create_file(value),
                        };
                        match res {
                            Ok(created) => {
                                // O item novo aparece selecionado e visível na lista.
                                self.reselect = vec![created.clone()];
                                self.undo.push(match kind {
                                    PromptKind::NewFolder => super::undo::UndoAction::CreatedFolder(created),
                                    PromptKind::NewFile => super::undo::UndoAction::CreatedFile(created),
                                });
                                keep = false;
                            }
                            Err(e) => *error = Some(e),
                        }
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::CopyConflict { paths, target, conflicts, as_root, kind } => {
                let moving = *kind == Transfer::Move;
                let title = if moving { "Mover: itens com o mesmo nome" } else { "Copiar: itens com o mesmo nome" };
                let keep_both = if moving { "Manter os dois" } else { "Copiar com outro nome" };
                let msg = format!("Já existem {} item(ns) com o mesmo nome em {}.", conflicts.len(), target.display());
                let note = if moving {
                    "Substituir mescla as pastas e troca arquivos de mesmo nome; a origem só é apagada se tudo for copiado sem erro. Manter os dois move com um sufixo no nome."
                } else {
                    "Substituir mescla as pastas e troca arquivos de mesmo nome (os demais do destino são mantidos). Copiar com outro nome cria uma cópia separada com sufixo."
                };
                let list = conflicts.clone();
                let r = content_dialog(ctx, title, Some(keep_both), Some("Substituir"), "Cancelar", DialogResult::Primary, |ui| {
                    ui.label(body(msg));
                    path_list(ui, &list);
                    ui.label(caption(note));
                });
                if let Some(choice) = r {
                    let mode = match choice {
                        DialogResult::Primary => Some(CopyConflictMode::Rename),
                        DialogResult::Secondary => Some(CopyConflictMode::Replace),
                        DialogResult::Close => None,
                    };
                    if let Some(mode) = mode {
                        let (pp, t) = (std::mem::take(paths), target.clone());
                        self.start_transfer(pp, t, *kind, mode, *as_root);
                    }
                    keep = false;
                }
            }
            Modal::OpenWith { path, apps, filter } => {
                let title = format!("Abrir “{}” com…", folder_display_name(path));
                let mut launch: Option<InstalledApp> = None;
                let r = content_dialog(ctx, &title, None, Some("Diálogo do sistema"), "Fechar", DialogResult::Close, |ui| {
                    search_box(ui, filter, "Filtrar aplicativos", f32::INFINITY);
                    let f = filter.to_lowercase();
                    let shown: Vec<&InstalledApp> = apps.iter().filter(|a| f.is_empty() || a.name.to_lowercase().contains(&f)).collect();
                    if shown.is_empty() {
                        ui.label(body("Nenhum aplicativo encontrado."));
                    }
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for app in shown {
                            let resp = list_item(ui, false, Some(icon::APP_WINDOW), &app.name);
                            let resp = match &app.description {
                                Some(d) => tooltip(resp, d),
                                None => resp,
                            };
                            if resp.clicked() {
                                launch = Some(app.clone());
                            }
                        }
                    });
                });
                if let Some(app) = launch {
                    if let Err(e) = crate::platform::desktop::launch_app_with_file(&app, path) {
                        self.toast(format!("Falha ao abrir com {}: {e}", app.name), ToastKind::Error);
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
            Modal::Compress { paths, format, level, name, password, encrypt_headers } => {
                let count = paths.len();
                let r = content_dialog(ctx, "Compactar com 7-Zip", Some("Compactar"), None, "Cancelar", DialogResult::Primary, |ui| {
                    ui.label(body("Nome do arquivo"));
                    text_box(ui, name, "Nome", f32::INFINITY);
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(body("Formato"));
                            let fmts = [CompressionFormat::SevenZ, CompressionFormat::Zip, CompressionFormat::Tar, CompressionFormat::Gzip, CompressionFormat::Xz];
                            let mut i = fmts.iter().position(|f| f == format).unwrap_or(0);
                            if combo_box(ui, "cmp-fmt", &mut i, &["7z", "zip", "tar", "gz", "xz"], 120.0) {
                                *format = fmts[i];
                            }
                        });
                        ui.vertical(|ui| {
                            ui.label(body("Nível"));
                            let lvls = [0u8, 1, 5, 7, 9];
                            let mut i = lvls.iter().position(|l| l == level).unwrap_or(2);
                            if combo_box(ui, "cmp-lvl", &mut i, &["Armazenar", "Rápido", "Normal", "Máximo", "Ultra"], 160.0) {
                                *level = lvls[i];
                            }
                        });
                    });
                    let can_pw = matches!(format, CompressionFormat::SevenZ | CompressionFormat::Zip);
                    ui.label(body("Senha (opcional)"));
                    enabled_if(ui, can_pw, |ui| text_field(ui, egui::TextEdit::singleline(password).password(true).hint_text("Senha").desired_width(FIELD_W)));
                    if *format == CompressionFormat::SevenZ {
                        enabled_if(ui, !password.is_empty(), |ui| checkbox(ui, encrypt_headers, "Criptografar nomes dos arquivos"));
                    }
                    ui.label(caption(format!("{count} item(ns) · o 7-Zip usa todos os núcleos (-mmt=on)")));
                });
                match r {
                    Some(DialogResult::Primary) if !name.trim().is_empty() => {
                        let opts = CompressionOptions {
                            format: *format,
                            level: *level,
                            password: (!password.is_empty()).then(|| password.clone()),
                            encrypt_headers: *encrypt_headers,
                            archive_name: Some(name.trim().to_string()),
                        };
                        self.ctrl.start_archive(ArchiveAction::Compress, std::mem::take(paths), opts);
                        self.show_ops_panel();
                        keep = false;
                    }
                    Some(DialogResult::Primary) => {}
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::LuksPassword { device, label, pass } => {
                let title = format!("Desbloquear {label}");
                let r = content_dialog(ctx, &title, Some("Desbloquear"), None, "Cancelar", DialogResult::Primary, |ui| {
                    ui.label(body("Volume criptografado (LUKS). A senha vai direto para o udisks e nunca é gravada em disco."));
                    let resp = text_field(ui, egui::TextEdit::singleline(pass).password(true).hint_text("Senha").desired_width(f32::INFINITY));
                    if !resp.has_focus() && pass.is_empty() {
                        resp.request_focus();
                    }
                });
                match r {
                    Some(DialogResult::Primary) if !pass.is_empty() => {
                        let pw = std::mem::take(pass);
                        self.ctrl.unlock_and_mount_luks(device.clone(), label.clone(), pw);
                        keep = false;
                    }
                    Some(DialogResult::Primary) => {}
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::PathInput { purpose, value } => {
                let r = content_dialog(ctx, "Informe o caminho", Some("Usar este caminho"), None, "Cancelar", DialogResult::Primary, |ui| {
                    ui.label(body("Nenhum seletor de arquivos do sistema (kdialog ou zenity) foi encontrado. Digite o caminho:"));
                    text_box(ui, value, "/caminho/para/pasta", f32::INFINITY);
                });
                match r {
                    Some(DialogResult::Primary) if !value.trim().is_empty() => {
                        let path = crate::linux_desktop::expand_user_path(value);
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
                let n = self.ctrl.state.active_operation_count();
                let r = content_dialog(ctx, "Há operações em andamento", Some("Cancelar e sair"), None, "Continuar trabalhando", DialogResult::Close, |ui| {
                    ui.label(body(format!("{n} operação(ões) ainda em execução. Ao sair, elas serão canceladas e os arquivos temporários removidos.")));
                });
                match r {
                    Some(DialogResult::Primary) => {
                        self.ctrl.state.close_after_cancel = true;
                        self.ctrl.state.cancel_all_operations();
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
