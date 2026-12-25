//! Campos da aba: avisos, nome, convidados e acesso de cada usuário.
use eframe::egui::{self, Align, Layout, RichText};

use super::dialogs::{Dialog, PasswordForm};
use super::{ShareForm, Task};
use crate::fluent::{self, icon as I};
use crate::gui::controls::choice;
use crate::platform::samba::{self, ShareAccess};

const ACCESS_W: f32 = 200.0;

impl ShareForm {
    pub(super) fn fields(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.setup.is_empty() {
            self.setup_notice(ui, ctx);
        }
        if self.enabled && !self.issues.is_empty() {
            self.permissions_notice(ui, ctx);
        }
        fluent::checkbox(
            ui,
            &mut self.enabled,
            t!(
                "Compartilhar esta pasta com outros computadores na rede local",
                "Share this folder with other computers on the local network"
            ),
        );
        ui.add_space(8.0);

        let enabled = self.enabled;
        fluent::enabled_if(ui, enabled, |ui| {
            fluent::card(ui, |ui| self.share_card(ui, ctx))
        });
        ui.add_space(8.0);
        let w = ui.available_width();
        if fluent::button_sized(
            ui,
            fluent::BtnKind::Standard,
            Some(I::INFO),
            t!("Mostrar o status do Samba", "Show Samba status"),
            w,
        )
        .clicked()
        {
            self.open_status(ctx);
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let valid = !self.enabled || samba::validate_share_name(&self.name).is_ok();
                let dirty = self.dirty();
                let can = dirty && valid;
                if fluent::enabled_if(ui, can, |ui| {
                    fluent::button(
                        ui,
                        fluent::BtnKind::Accent,
                        Some(I::CHECK),
                        t!("Aplicar", "Apply"),
                    )
                })
                .clicked()
                {
                    self.apply(ctx);
                }
                if fluent::enabled_if(ui, dirty, |ui| {
                    fluent::button(ui, fluent::BtnKind::Standard, None, t!("Desfazer", "Undo"))
                })
                .clicked()
                {
                    self.reload(ctx, false);
                }
            });
        });
    }

    /// O que falta neste computador, com o botão para preparar.
    fn setup_notice(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        fluent::info_bar(
            ui,
            fluent::Severity::Warning,
            t!(
                "Este computador ainda não está pronto para compartilhar",
                "This computer is not ready to share yet"
            ),
            &tf!(
                "Falta {}. Ao aplicar, isso é feito automaticamente: pede a senha de administrador uma vez e libera o Samba no firewall, se houver um ativo.",
                "Still needed: {}. When you apply, this is done automatically: it asks for the administrator password once and allows Samba through the firewall, if one is active.",
                self.setup.join("; ")
            ),
            false,
        );
        if notice_button(ui, t!("Preparar agora (root)", "Prepare now (root)")) {
            self.start_setup(ctx, false);
        }
        ui.add_space(fluent::SP_S);
    }

    /// Pastas em que os outros usuários não conseguem entrar, com o botão para corrigir.
    fn permissions_notice(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let list: Vec<String> = self
            .issues
            .iter()
            .take(4)
            .map(|i| i.path.to_string_lossy().into_owned())
            .collect();
        let more = if self.issues.len() > 4 {
            tf!(" e mais {}", " and {} more", self.issues.len() - 4)
        } else {
            String::new()
        };
        fluent::info_bar(
            ui,
            fluent::Severity::Warning,
            t!(
                "Esta pasta necessita permissões extras para o compartilhamento funcionar",
                "This folder needs extra permissions for sharing to work"
            ),
            &tf!(
                "Outros usuários e convidados precisam poder entrar em: {}{more}.",
                "Other users and guests need to be able to enter: {}{more}.",
                list.join(", ")
            ),
            false,
        );
        let needs_root = self.issues.iter().any(|i| !i.owned_by_me);
        let label = if needs_root {
            t!("Corrigir permissões (root)", "Fix permissions (root)")
        } else {
            t!("Corrigir permissões", "Fix permissions")
        };
        if notice_button(ui, label) {
            let issues = self.issues.clone();
            let path = self.path.clone();
            self.start(
                ctx,
                t!("Corrigindo permissões…", "Fixing permissions…"),
                move || {
                    samba::fix_permissions(&issues)?;
                    Ok(Task::Permissions(samba::permission_issues(&path)))
                },
            );
        }
        ui.add_space(8.0);
    }

    fn share_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.label(fluent::body(t!("Nome", "Name")));
            ui.add_space(fluent::SP_S);
            let btn_w = 150.0;
            let w = (ui.available_width() - btn_w - fluent::SP_S).max(120.0);
            fluent::text_box(
                ui,
                &mut self.name,
                t!("Nome do compartilhamento", "Share name"),
                w,
            );
            if fluent::button(
                ui,
                fluent::BtnKind::Standard,
                Some(I::LINK),
                t!("Ver endereços", "View addresses"),
            )
            .clicked()
            {
                let name = self.name.trim().to_string();
                self.start(
                    ctx,
                    t!("Lendo endereços…", "Reading addresses…"),
                    move || Ok(Task::Addresses(samba::share_addresses(&name))),
                );
            }
        });
        if let Err(e) = samba::validate_share_name(&self.name) {
            ui.label(RichText::new(e).size(12.0).color(fluent::pal().critical));
        }
        ui.add_space(4.0);
        fluent::checkbox(
            ui,
            &mut self.guest_ok,
            t!(
                "Permitir que convidados se conectem",
                "Allow guests to connect"
            ),
        );
        ui.add_space(8.0);
        fluent::divider(ui);
        ui.add_space(4.0);
        ui.label(fluent::caption(t!(
            "Permissões de acesso",
            "Access permissions"
        )));
        ui.add_space(4.0);
        self.access_rows(ui);
    }

    fn access_rows(&mut self, ui: &mut egui::Ui) {
        let options = [
            (
                ShareAccess::None,
                t!("Sem acesso definido", "No access set"),
            ),
            (ShareAccess::Read, t!("Somente leitura", "Read only")),
            (ShareAccess::Full, t!("Controle total", "Full control")),
            (ShareAccess::Deny, t!("Negado", "Denied")),
        ];
        let mut change_password = false;
        for (i, row) in self.rows.iter_mut().enumerate() {
            let who = &row.user;
            ui.horizontal(|ui| {
                ui.set_min_height(fluent::CONTROL_H + 4.0);
                let shown = if who == "Everyone" {
                    t!("Todos (Everyone)", "Everyone")
                } else {
                    who.as_str()
                };
                let icon = if who == "Everyone" { I::GLOBE } else { I::USER };
                // Rótulo com largura fixa: o resto da linha (senha + acesso) vem da direita.
                let label_w = (ui.available_width() - ACCESS_W - 170.0).max(120.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(label_w, fluent::CONTROL_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(label_w);
                        ui.label(fluent::icon_text(icon, 16.0).color(fluent::pal().text_secondary));
                        ui.add(egui::Label::new(fluent::body(shown)).truncate());
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let id = format!("share-acc-{i}");
                    choice(ui, &id, &mut row.selected, &options, ACCESS_W);
                    if *who == self.me
                        && fluent::button(
                            ui,
                            fluent::BtnKind::Standard,
                            Some(I::LOCK),
                            t!("Alterar senha…", "Change password…"),
                        )
                        .clicked()
                    {
                        change_password = true;
                    }
                });
            });
        }
        if change_password {
            self.dialog = Dialog::Password(PasswordForm::new(self.me.clone()));
        }
    }
}

/// Botão à direita, logo abaixo de um aviso.
fn notice_button(ui: &mut egui::Ui, label: &str) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            fluent::button(ui, fluent::BtnKind::Standard, Some(I::KEY), label).clicked()
        })
        .inner
    })
    .inner
}
