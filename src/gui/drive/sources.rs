//! O que salvar: escolha, lista e início do backup.
use eframe::egui;
use std::path::Path;

use super::DrivePanel;
use crate::app::drive::{Job, Remote};
use crate::core::models::folder_display_name;
use crate::fluent::*;
use crate::gui::desktop::{DialogPurpose, NativeDialogs};

impl DrivePanel {
    pub(super) fn sources_ui(
        &mut self,
        ui: &mut egui::Ui,
        dialogs: &NativeDialogs,
        current: &Path,
        remote: &Remote,
    ) {
        card(ui, |ui| {
            ui.label(body_strong(t!(
                "O que você quer salvar?",
                "What would you like to back up?"
            )));
            ui.label(caption(t!("As cópias ficam em GTFiles/Atual. Se você apagar um arquivo no computador, a cópia continua no Drive.","Copies go to GTFiles/Atual. Deleting a file on your computer keeps its copy on Drive.")));
            self.source_buttons(ui, dialogs, current);
            if self.sources.is_empty() {
                ui.label(caption(t!(
                    "Você também pode arrastar arquivos e pastas para esta janela.",
                    "You can also drag files and folders into this window."
                )));
            } else {
                self.source_list(ui);
            }
            ui.add_space(SP_S);
            self.backup_buttons(ui, remote);
        });
    }

    fn source_buttons(&mut self, ui: &mut egui::Ui, dialogs: &NativeDialogs, current: &Path) {
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                if self.sources.is_empty() {
                    BtnKind::Accent
                } else {
                    BtnKind::Standard
                },
                Some(icon::FOLDER),
                t!("Escolher pasta", "Choose folder"),
            )
            .clicked()
            {
                dialogs.pick_folder(
                    ui.ctx(),
                    t!("Adicionar ao backup", "Add to backup"),
                    current,
                    DialogPurpose::DriveSource,
                );
            }
            if button(
                ui,
                BtnKind::Subtle,
                None,
                t!("Usar pasta atual", "Use current folder"),
            )
            .clicked()
            {
                self.add_sources(vec![current.to_owned()]);
            }
            if !self.sources.is_empty()
                && button(
                    ui,
                    BtnKind::Subtle,
                    None,
                    t!("Limpar seleção", "Clear selection"),
                )
                .clicked()
            {
                self.sources.clear();
                self.notice = None;
            }
        });
    }

    fn source_list(&mut self, ui: &mut egui::Ui) {
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("backup-files")
            .max_height(136.0)
            .show_rows(ui, 32.0, self.sources.len(), |ui, rows| {
                for i in rows {
                    ui.horizontal(|ui| {
                        if icon_button(ui, icon::X, t!("Remover da lista", "Remove from list"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        let path = &self.sources[i];
                        let full = path.to_string_lossy();
                        ui.add(egui::Label::new(body(folder_display_name(path))).truncate())
                            .on_hover_text(full.as_ref());
                        if let Some(parent) = path.parent()
                            && ui.available_width() > 48.0
                        {
                            ui.add(egui::Label::new(caption(parent.to_string_lossy())).truncate())
                                .on_hover_text(full.as_ref());
                        }
                    });
                }
            });
        if let Some(i) = remove {
            self.sources.remove(i);
            self.notice = None;
        }
    }

    fn backup_buttons(&mut self, ui: &mut egui::Ui, remote: &Remote) {
        ui.horizontal_wrapped(|ui| {
            if !self.sources.is_empty() {
                for (preview, kind, text) in [
                    (false, BtnKind::Accent, t!("Fazer backup", "Back up now")),
                    (true, BtnKind::Standard, t!("Simular", "Preview")),
                ] {
                    if button(ui, kind, None, text).clicked() {
                        self.start(Job::Backup {
                            remote: remote.clone(),
                            sources: self.sources.clone(),
                            preview,
                        });
                    }
                }
            }
            if button(
                ui,
                BtnKind::Standard,
                Some(icon::DOWNLOAD_SIMPLE),
                t!("Histórico e restauração", "History and restore"),
            )
            .clicked()
            {
                self.start(Job::Browse(remote.clone(), String::new()));
            }
        });
    }
}
