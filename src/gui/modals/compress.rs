//! Compactação com o 7-Zip: formato, nível e senha.
use eframe::egui;
use std::path::PathBuf;

use crate::app::archive::{ArchiveAction, CompressionFormat, CompressionOptions};
use crate::core::models::folder_display_name;
use crate::fluent::*;
use crate::gui::app::GtApp;
use crate::gui::controls::choice;

const PASSWORD_W: f32 = 340.0;

pub struct Compress {
    paths: Vec<PathBuf>,
    format: CompressionFormat,
    level: u8,
    name: String,
    password: String,
    encrypt_headers: bool,
}

impl Compress {
    pub(super) fn new(paths: Vec<PathBuf>) -> Self {
        let name = if paths.len() == 1 {
            folder_display_name(&paths[0])
        } else {
            paths
                .first()
                .and_then(|p| p.parent())
                .map(folder_display_name)
                .unwrap_or_else(|| t!("Arquivo", "File").into())
        };
        Self {
            paths,
            format: CompressionFormat::SevenZ,
            level: 5,
            name,
            password: String::new(),
            encrypt_headers: false,
        }
    }

    fn fields(&mut self, ui: &mut egui::Ui) {
        ui.label(body(t!("Nome do arquivo", "File name")));
        text_box(ui, &mut self.name, t!("Nome", "Name"), f32::INFINITY);
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(body(t!("Formato", "Format")));
                let formats = [
                    (CompressionFormat::SevenZ, "7z"),
                    (CompressionFormat::Zip, "zip"),
                    (CompressionFormat::Tar, "tar"),
                    (CompressionFormat::Gzip, "gz"),
                    (CompressionFormat::Xz, "xz"),
                ];
                choice(ui, "cmp-fmt", &mut self.format, &formats, 120.0);
            });
            ui.vertical(|ui| {
                ui.label(body(t!("Nível", "Level")));
                let levels = [
                    (0, t!("Armazenar", "Store")),
                    (1, t!("Rápido", "Fast")),
                    (5, "Normal"),
                    (7, t!("Máximo", "Maximum")),
                    (9, "Ultra"),
                ];
                choice(ui, "cmp-lvl", &mut self.level, &levels, 160.0);
            });
        });
        let accepts_password = matches!(
            self.format,
            CompressionFormat::SevenZ | CompressionFormat::Zip
        );
        ui.label(body(t!("Senha (opcional)", "Password (optional)")));
        enabled_if(ui, accepts_password, |ui| {
            text_field(
                ui,
                egui::TextEdit::singleline(&mut self.password)
                    .password(true)
                    .hint_text(t!("Senha", "Password"))
                    .desired_width(PASSWORD_W),
            )
        });
        if self.format == CompressionFormat::SevenZ {
            enabled_if(ui, !self.password.is_empty(), |ui| {
                checkbox(
                    ui,
                    &mut self.encrypt_headers,
                    t!("Criptografar nomes dos arquivos", "Encrypt file names"),
                )
            });
        }
        let count = self.paths.len();
        ui.label(caption(tf!(
            "{count} item(ns) · o 7-Zip usa todos os núcleos (-mmt=on)",
            "{count} item(s) · 7-Zip uses all cores (-mmt=on)"
        )));
    }

    fn options(&self) -> CompressionOptions {
        CompressionOptions {
            format: self.format,
            level: self.level,
            password: (!self.password.is_empty()).then(|| self.password.clone()),
            encrypt_headers: self.encrypt_headers,
            archive_name: Some(self.name.trim().to_string()),
        }
    }
}

impl GtApp {
    pub(super) fn show_compress(&mut self, ctx: &egui::Context, form: &mut Compress) -> bool {
        let r = content_dialog(
            ctx,
            t!("Compactar com 7-Zip", "Compress with 7-Zip"),
            Some(t!("Compactar", "Compress")),
            None,
            t!("Cancelar", "Cancel"),
            DialogResult::Primary,
            |ui| form.fields(ui),
        );
        match r {
            Some(DialogResult::Primary) if !form.name.trim().is_empty() => {
                let paths = std::mem::take(&mut form.paths);
                self.ctrl
                    .start_archive(ArchiveAction::Compress, paths, form.options());
                self.show_ops_panel();
                false
            }
            Some(DialogResult::Primary) | None => true,
            Some(_) => false,
        }
    }
}
