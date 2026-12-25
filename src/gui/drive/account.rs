//! Conta de destino, espaço livre e desconexão.
use eframe::egui;

use super::{DRIVE_WEB, DrivePanel, help_link, label};
use crate::app::drive::{Job, Kind, Remote};
use crate::core::models::format_size;
use crate::fluent::*;

impl DrivePanel {
    pub(super) fn account_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(current) = self.remotes.get(self.index).cloned() {
            card(ui, |ui| self.account_card(ui, &current));
        }
    }

    fn account_card(&mut self, ui: &mut egui::Ui, current: &Remote) {
        ui.horizontal_wrapped(|ui| {
            ui.label(body_strong(t!("Destino", "Destination")));
            if self.remotes.len() > 1 {
                let names: Vec<_> = self.remotes.iter().map(label).collect();
                if combo_box(ui, "drive-account", &mut self.index, &names, 240.0) {
                    self.space = None;
                    self.forget = false;
                    self.browser = None;
                    self.notice = None;
                }
            } else {
                ui.label(body(label(current)));
            }
            if let Some(space) = &self.space {
                let size = |s: Option<u64>| s.map(format_size).unwrap_or_else(|| "—".into());
                ui.label(caption(tf!(
                    "Livre: {}  ·  Total: {}",
                    "Free: {}  ·  Total: {}",
                    size(space.free),
                    size(space.total)
                )));
            } else if button(
                ui,
                BtnKind::Subtle,
                Some(icon::HARD_DRIVES),
                t!("Ver espaço livre", "Check free space"),
            )
            .clicked()
            {
                self.start(Job::Space(current.clone()));
            }
            if current.kind == Kind::Managed
                && button(ui, BtnKind::Subtle, None, t!("Desconectar…", "Disconnect…")).clicked()
            {
                self.forget = !self.forget;
            }
        });
        if self.forget && current.kind == Kind::Managed {
            self.forget_ui(ui);
        }
        if current.kind == Kind::Crypt {
            ui.label(caption(t!("Confira se o destino criptografado aponta para o Google Drive. Guarde a chave fora do backup.","Check that your encrypted destination points to Google Drive. Store the key outside your backup.")));
        }
        ui.horizontal_wrapped(|ui| {
            if !self.remotes.iter().any(|r| r.kind == Kind::Managed)
                && button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::USER),
                    t!("Configurar conexão própria", "Set up your own connection"),
                )
                .clicked()
            {
                self.setup = true;
            }
            help_link(
                ui,
                t!("Abrir o Drive no navegador", "Open Drive in browser"),
                DRIVE_WEB,
            );
        });
    }

    /// Confirmação para remover as credenciais deste computador.
    fn forget_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(body(t!("Remover as credenciais locais? Seus backups permanecem no Drive. Para revogar o acesso, use sua Conta Google.","Remove local credentials? Backups stay on Drive. Revoke access in your Google Account.")));
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                BtnKind::Standard,
                None,
                t!("Remover conexão", "Remove connection"),
            )
            .clicked()
            {
                self.start(Job::Forget);
            }
            if button(ui, BtnKind::Subtle, None, t!("Cancelar", "Cancel")).clicked() {
                self.forget = false;
            }
        });
    }
}
