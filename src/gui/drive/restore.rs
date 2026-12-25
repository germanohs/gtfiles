//! Histórico no Drive e restauração.
use eframe::egui;
use std::path::Path;

use super::DrivePanel;
use crate::app::drive::{Entry, Job, Remote};
use crate::fluent::*;
use crate::gui::desktop::{DialogPurpose, NativeDialogs};

impl DrivePanel {
    pub(super) fn restore_ui(
        &mut self,
        ui: &mut egui::Ui,
        dialogs: &NativeDialogs,
        current: &Path,
        remote: &Remote,
    ) {
        let Some((path, entries)) = &self.browser else {
            return;
        };
        let mut browse = None;
        let mut close = false;
        let ctx = ui.ctx().clone();
        let restore = |item: String| {
            dialogs.pick_folder(
                &ctx,
                t!("Restaurar em nova subpasta", "Restore in a new subfolder"),
                current,
                DialogPurpose::DriveRestore(remote.clone(), item),
            )
        };
        card(ui, |ui| {
            ui.label(body_strong(format!("GTFiles/{path}")));
            ui.label(caption(t!("Atual contém as cópias mais recentes. Cada data do histórico contém só os itens substituídos. A restauração cria uma subpasta nova.","Atual contains the latest copies. Each history date holds only replaced items. Restoring creates a new subfolder.")));
            ui.horizontal_wrapped(|ui| {
                close = button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::ARROW_LEFT),
                    t!("Voltar ao backup", "Back to backup"),
                )
                .clicked();
                if !path.is_empty() {
                    if button(
                        ui,
                        BtnKind::Standard,
                        Some(icon::ARROW_UP),
                        t!("Subir", "Up"),
                    )
                    .clicked()
                    {
                        browse = Some(path.rsplit_once('/').map_or("", |p| p.0).to_string());
                    }
                    if button(
                        ui,
                        BtnKind::Accent,
                        Some(icon::DOWNLOAD_SIMPLE),
                        t!("Restaurar pasta", "Restore folder"),
                    )
                    .clicked()
                    {
                        restore(path.clone());
                    }
                }
            });
            if entries.is_empty() {
                ui.label(caption(t!(
                    "Nenhum item nesta pasta.",
                    "No items in this folder."
                )));
            }
            if let Some(entry) = entry_list(ui, path, entries) {
                let item = if path.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{path}/{}", entry.name)
                };
                if entry.is_dir {
                    browse = Some(item);
                } else {
                    restore(item);
                }
            }
        });
        if close {
            self.browser = None;
        }
        if let Some(path) = browse {
            self.start(Job::Browse(remote.clone(), path));
        }
    }
}

/// Itens da pasta aberta. Devolve o que foi clicado.
fn entry_list<'a>(ui: &mut egui::Ui, path: &str, entries: &'a [Entry]) -> Option<&'a Entry> {
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt(("restore", path))
        .max_height(330.0)
        .show_rows(ui, 40.0, entries.len(), |ui, rows| {
            for i in rows {
                let entry = &entries[i];
                let icon = if entry.is_dir {
                    icon::FOLDER
                } else {
                    icon::DOWNLOAD_SIMPLE
                };
                if list_item(ui, false, Some(icon), &entry.name).clicked() {
                    clicked = Some(entry);
                }
            }
        });
    clicked
}
