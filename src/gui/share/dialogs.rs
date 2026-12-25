//! Diálogos da aba: endereços, senha do Samba e status do serviço.
use eframe::egui::{self, Align, Layout, RichText};

use super::{ShareForm, Task, busy_row};
use crate::fluent::{self, icon as I};
use crate::platform::samba;

#[derive(Default)]
pub(super) enum Dialog {
    #[default]
    None,
    Addresses(Vec<(String, String)>),
    Password(PasswordForm),
    Status {
        rows: Vec<(String, String, bool)>,
        connections: Option<Result<String, String>>,
    },
}

/// O que o usuário pediu no diálogo aberto.
enum Action {
    Close,
    SetPassword(String, String),
    ReadConnections,
}

impl ShareForm {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        let busy = self.busy.is_some();
        let action = match &mut self.dialog {
            Dialog::None => None,
            Dialog::Addresses(addresses) => addresses_dialog(ctx, addresses),
            Dialog::Password(form) => form.show(ctx, busy),
            Dialog::Status { rows, connections } => {
                status_dialog(ctx, rows, connections.as_ref(), busy)
            }
        };
        match action {
            None => {}
            Some(Action::Close) => self.dialog = Dialog::None,
            Some(Action::SetPassword(user, pw)) => self.start(
                ctx,
                t!("Definindo a senha do Samba…", "Setting the Samba password…"),
                move || Ok(Task::Password(samba::set_samba_password(&user, &pw))),
            ),
            Some(Action::ReadConnections) => self.start(
                ctx,
                t!("Lendo conexões…", "Reading connections…"),
                || Ok(Task::Connections(samba::samba_connections())),
            ),
        }
    }
}

fn addresses_dialog(ctx: &egui::Context, addresses: &[(String, String)]) -> Option<Action> {
    fluent::content_dialog(
        ctx,
        t!("Endereços do compartilhamento", "Share addresses"),
        None,
        None,
        t!("Fechar", "Close"),
        fluent::DialogResult::Close,
        |ui| {
            ui.label(fluent::caption(t!(
                "Use um destes endereços em outro computador da rede:",
                "Use one of these addresses on another computer on the network:"
            )));
            ui.add_space(8.0);
            for (label, addr) in addresses {
                ui.horizontal(|ui| {
                    ui.add_sized([110.0, 20.0], egui::Label::new(fluent::caption(label)));
                    ui.add(egui::Label::new(fluent::body(addr)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if fluent::icon_button(ui, I::COPY, t!("Copiar", "Copy")).clicked() {
                            ui.ctx().copy_text(addr.clone());
                        }
                    });
                });
            }
        },
    )
    .map(|_| Action::Close)
}

pub(super) struct PasswordForm {
    user: String,
    pw: String,
    confirm: String,
    pub(super) error: Option<String>,
}

impl PasswordForm {
    pub(super) fn new(user: String) -> Self {
        Self {
            user,
            pw: String::new(),
            confirm: String::new(),
            error: None,
        }
    }

    fn show(&mut self, ctx: &egui::Context, busy: bool) -> Option<Action> {
        let user = &self.user;
        let title = tf!("Senha do Samba de {user}", "Samba password for {user}");
        let mut submit = false;
        let r = fluent::content_dialog(
            ctx,
            &title,
            Some(t!("Definir senha", "Set password")),
            None,
            t!("Cancelar", "Cancel"),
            fluent::DialogResult::Primary,
            |ui| {
                ui.label(fluent::caption(t!("Outros computadores usam esta senha para entrar no compartilhamento. Ela é separada da senha de login. Pede a senha de administrador.", "Other computers use this password to access the share. It is separate from the login password. Asks for the administrator password.")));
                ui.add_space(8.0);
                ui.label(fluent::body(t!("Nova senha", "New password")));
                let w = ui.available_width();
                fluent::text_field(
                    ui,
                    egui::TextEdit::singleline(&mut self.pw)
                        .password(true)
                        .desired_width(w),
                );
                ui.add_space(6.0);
                ui.label(fluent::body(t!("Confirmar senha", "Confirm password")));
                let r = fluent::text_field(
                    ui,
                    egui::TextEdit::singleline(&mut self.confirm)
                        .password(true)
                        .desired_width(w),
                );
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if let Some(e) = &self.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).size(12.0).color(fluent::pal().critical));
                }
                if busy {
                    ui.add_space(6.0);
                    waiting_admin(ui);
                }
            },
        );
        match r {
            Some(fluent::DialogResult::Primary) => submit = true,
            Some(_) => return Some(Action::Close),
            None => {}
        }
        if !submit || busy {
            return None;
        }
        if self.pw.is_empty() {
            self.error = Some(t!("Informe a senha.", "Enter the password.").into());
        } else if self.pw != self.confirm {
            self.error = Some(t!("As senhas não conferem.", "The passwords do not match.").into());
        } else {
            self.error = None;
            return Some(Action::SetPassword(self.user.clone(), self.pw.clone()));
        }
        None
    }
}

fn status_dialog(
    ctx: &egui::Context,
    rows: &[(String, String, bool)],
    connections: Option<&Result<String, String>>,
    busy: bool,
) -> Option<Action> {
    let p = fluent::pal();
    let r = fluent::content_dialog(
        ctx,
        t!("Status do Samba", "Samba status"),
        Some(t!("Ver conexões (root)", "View connections (root)")),
        None,
        t!("Fechar", "Close"),
        fluent::DialogResult::Close,
        |ui| {
            for (label, value, ok) in rows {
                ui.horizontal_top(|ui| {
                    let (icon, col) = if *ok {
                        (I::CHECK_CIRCLE, p.success)
                    } else {
                        (I::WARNING, p.caution)
                    };
                    ui.label(fluent::icon_text(icon, 16.0).color(col));
                    ui.add_sized([210.0, 20.0], egui::Label::new(fluent::caption(label)));
                    ui.add(egui::Label::new(fluent::body(value)).wrap());
                });
            }
            match connections {
                Some(Ok(t)) => {
                    ui.add_space(8.0);
                    ui.label(fluent::body_strong(t!(
                        "Conexões ativas",
                        "Active connections"
                    )));
                    ui.add(
                        egui::Label::new(
                            RichText::new(if t.is_empty() {
                                t!("Nenhuma.", "None.")
                            } else {
                                t.as_str()
                            })
                            .monospace()
                            .size(11.0),
                        )
                        .wrap(),
                    );
                }
                Some(Err(e)) => {
                    ui.add_space(8.0);
                    ui.label(RichText::new(e.as_str()).size(12.0).color(p.critical));
                }
                None if busy => {
                    ui.add_space(8.0);
                    waiting_admin(ui);
                }
                None => {}
            }
        },
    );
    match r {
        Some(fluent::DialogResult::Primary) => (!busy).then_some(Action::ReadConnections),
        Some(_) => Some(Action::Close),
        None => None,
    }
}

fn waiting_admin(ui: &mut egui::Ui) {
    busy_row(
        ui,
        t!(
            "Aguardando a autenticação de administrador…",
            "Waiting for administrator authentication…"
        ),
    );
}
