//! Diálogos da aba: endereços, senha do Samba e status do serviço.
use kit_rune::prelude::*;
use kit_rune::rune::{SecretString, Waker};
use kit_rune::rune_kit::Callout;

use super::{ShareForm, Task, act};
use crate::gui::app::GtApp;
use crate::gui::controls::tool;
use crate::gui::properties::{heading, waiting};
use crate::platform::samba;

/// Chave do campo "Nova senha", que recebe o foco ao abrir o diálogo.
pub(super) const PASSWORD: &str = "share-password";

/// O diálogo aberto por cima da janela de propriedades.
#[derive(Default)]
pub(super) enum Sheet {
    #[default]
    None,
    Addresses(Vec<(String, String)>),
    Password(Box<PasswordForm>),
    Status {
        rows: Vec<(String, String, bool)>,
        connections: Option<Result<String, String>>,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum PasswordError {
    Empty,
    Mismatch,
    /// O sistema não definiu a senha; o texto diz por quê.
    Refused(String),
}

pub(super) struct PasswordForm {
    user: String,
    /// Os dois campos apagam o que guardam ao serem descartados.
    pub(super) password: TextEdit,
    pub(super) confirm: TextEdit,
    pub(super) error: Option<PasswordError>,
}

impl PasswordForm {
    pub(super) fn new(user: String) -> Self {
        Self {
            user,
            password: TextEdit::default().secure(),
            confirm: TextEdit::default().secure(),
            error: None,
        }
    }

    fn check(&self) -> Option<PasswordError> {
        if self.password.text.is_empty() {
            Some(PasswordError::Empty)
        } else if self.password.text != self.confirm.text {
            Some(PasswordError::Mismatch)
        } else {
            None
        }
    }
}

impl ShareForm {
    fn password_form(&mut self) -> Option<&mut PasswordForm> {
        match &mut self.sheet {
            Sheet::Password(form) => Some(form),
            _ => None,
        }
    }

    pub(super) fn submit_password(&mut self, waker: &Waker) {
        if self.busy.is_some() {
            return;
        }
        let Some(form) = self.password_form() else {
            return;
        };
        form.error = form.check();
        if form.error.is_some() {
            return;
        }
        let user = form.user.clone();
        let password = SecretString::from(&*form.password.text);
        self.start(
            waker,
            t!("Definindo a senha do Samba…", "Setting the Samba password…"),
            move || {
                let result = password.expose_secret(|pw| samba::set_samba_password(&user, pw));
                Ok(Task::Password(result))
            },
        );
    }

    /// Com ou sem sucesso, a senha já foi usada e sai da memória.
    pub(super) fn password_answered(&mut self, result: Result<(), String>) {
        match (result, self.password_form()) {
            (Ok(()), _) => {
                self.sheet = Sheet::None;
                self.error = None;
                self.notice = Some(t!("Senha do Samba definida.", "Samba password set.").into());
            }
            (Err(error), Some(form)) => {
                *form = PasswordForm::new(std::mem::take(&mut form.user));
                form.error = Some(PasswordError::Refused(error));
            }
            (Err(error), None) => self.error = Some(error),
        }
    }

    pub(in crate::gui) fn dialogs(&self, k: &Kit, id: u64, layer: &mut Vec<El>) {
        let busy = self.busy.is_some();
        let shown = match &self.sheet {
            Sheet::None => return,
            Sheet::Addresses(addresses) => addresses_dialog(k, id, addresses),
            Sheet::Password(form) => form.dialog(k, id, busy),
            Sheet::Status { rows, connections } => {
                status_dialog(k, id, rows, connections.as_ref(), busy)
            }
        };
        let shown = shown
            .open(true)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            // Um clique fora jogaria fora a senha digitada.
            .click_outside(false)
            .on_close(close(id));
        dialog(shown, k, layer);
    }
}

/// Fecha o diálogo e devolve o foco à janela de propriedades. A senha digitada é apagada.
fn close(id: u64) -> impl Fn(&mut GtApp) + 'static {
    move |s| {
        if let Some(form) = s.properties.share_form(id) {
            form.sheet = Sheet::None;
            s.properties.focus_window(id);
        }
    }
}

fn close_button(k: &Kit, id: u64, label: &str) -> El {
    Button::new(label)
        .on_press(close(id))
        .build(k)
        .key("share-dismiss")
}

fn footer(buttons: impl IntoIterator<Item = El>) -> El {
    row().gap(8.0).flex_wrap().justify_end().children(buttons)
}

fn addresses_dialog(k: &Kit, id: u64, addresses: &[(String, String)]) -> Dialog {
    let rows = addresses.iter().enumerate().map(|(i, (label, address))| {
        let copied = address.clone();
        let copy = tool(&icon::COPY, &tf!("Copiar {address}", "Copy {address}"))
            .help(t!("Copiar", "Copy"))
            .on_press(move |s: &mut GtApp, tx: &mut Tx| s.copy_text(tx, copied.clone()))
            .build(k)
            .key(format!("share-copy-{i}"));
        let words = row()
            .grow(1.0)
            .min_w(0.0)
            .gaps(8.0, 0.0)
            .flex_wrap()
            .child(
                text(label.as_str())
                    .selectable(true)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .w(130.0),
            )
            .child(
                text(address.as_str())
                    .selectable(true)
                    .font(k.ty.ui)
                    .grow(1.0)
                    .wrap_anywhere(),
            );
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(words)
            .child(copy)
    });
    Dialog::new(
        "share-sheet",
        t!("Endereços do compartilhamento", "Share addresses"),
    )
    .description(t!(
        "Use um destes endereços em outro computador da rede:",
        "Use one of these addresses on another computer on the network:"
    ))
    .width(520.0)
    .child(col().w_full().gap(8.0).children(rows))
    .footer(footer([close_button(k, id, t!("Fechar", "Close"))]))
}

impl PasswordForm {
    fn dialog(&self, k: &Kit, id: u64, busy: bool) -> Dialog {
        let user = &self.user;
        let error = self.error.as_ref();
        let empty = (error == Some(&PasswordError::Empty))
            .then(|| t!("Informe a senha.", "Enter the password."));
        let mismatch = (error == Some(&PasswordError::Mismatch))
            .then(|| t!("As senhas não conferem.", "The passwords do not match."));
        let refused = match error {
            Some(PasswordError::Refused(reason)) => Some(
                Callout::danger()
                    .title(t!("Não foi possível concluir", "Could not complete"))
                    .description(reason.as_str())
                    .wrap_anywhere()
                    .role("alert")
                    .build(k)
                    .key("share-refused"),
            ),
            _ => None,
        };
        let label = t!("Nova senha", "New password");
        let password = TextInput::new(&self.password)
            .label(label)
            .secure()
            .width(None)
            .invalid(empty.is_some())
            .on_edit_opt(move |s: &mut GtApp| {
                let form = s.properties.share_form(id)?.password_form()?;
                Some(&mut form.password)
            })
            .build(k)
            .key(PASSWORD);
        let password = Field::new().label(label).error_opt(empty).control(password);
        let label = t!("Confirmar senha", "Confirm password");
        let confirm = TextInput::new(&self.confirm)
            .label(label)
            .secure()
            .width(None)
            .invalid(mismatch.is_some())
            .on_edit_opt(move |s: &mut GtApp| {
                let form = s.properties.share_form(id)?.password_form()?;
                Some(&mut form.confirm)
            })
            .on_submit({
                let submit = act(id, ShareForm::submit_password);
                move |s: &mut GtApp, _: &mut Tx| submit(s)
            })
            .build(k)
            .key("share-password-confirm");
        let confirm = Field::new()
            .label(label)
            .error_opt(mismatch)
            .control(confirm);
        let fields = col()
            .w_full()
            .gap(12.0)
            .children(refused)
            .child(password.build(k).key("share-password-field"))
            .child(confirm.build(k).key("share-confirm-field"))
            .children(busy.then(|| waiting_admin(k)));
        Dialog::new(
            "share-sheet",
            tf!("Senha do Samba de {user}", "Samba password for {user}"),
        )
        .description(t!(
            "Outros computadores usam esta senha para entrar no compartilhamento. Ela é separada da senha de login. Pede a senha de administrador.",
            "Other computers use this password to access the share. It is separate from the login password. Asks for the administrator password."
        ))
        .width(440.0)
        .child(fields)
        .footer(footer([
            close_button(k, id, t!("Cancelar", "Cancel")),
            primary(k, t!("Definir senha", "Set password"))
                .disabled(busy)
                .on_press(act(id, ShareForm::submit_password))
                .build(k)
                .key("share-confirm"),
        ]))
    }
}

fn status_dialog(
    k: &Kit,
    id: u64,
    rows: &[(String, String, bool)],
    connections: Option<&Result<String, String>>,
    busy: bool,
) -> Dialog {
    let rows = rows.iter().map(|(label, value, ok)| {
        let (glyph, color) = if *ok {
            (&icon::CHECK_CIRCLE, k.c.success.fg)
        } else {
            (&icon::WARNING, k.c.warning.fg)
        };
        let words = row()
            .grow(1.0)
            .min_w(0.0)
            .gaps(8.0, 0.0)
            .flex_wrap()
            .child(
                text(label.as_str())
                    .selectable(true)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .w(200.0)
                    .wrap(),
            )
            .child(
                text(value.as_str())
                    .selectable(true)
                    .font(k.ty.ui)
                    .grow(1.0)
                    .wrap_anywhere(),
            );
        row()
            .w_full()
            .gap(8.0)
            .items_start()
            .child(icon(glyph, 16.0).color(color).a11y_hidden())
            .child(words)
    });
    let found = match connections {
        Some(Ok(list)) => {
            let list = if list.is_empty() {
                t!("Nenhuma.", "None.")
            } else {
                list.as_str()
            };
            let list = text(list).selectable(true).font(k.ty.mono).wrap_anywhere();
            let title = heading(t!("Conexões ativas", "Active connections"));
            Some(col().w_full().gap(8.0).child(title).child(list))
        }
        Some(Err(error)) => Some(
            text(error.as_str())
                .selectable(true)
                .font(k.ty.ui)
                .color(k.c.danger.fg)
                .role("alert")
                .wrap_anywhere(),
        ),
        None => busy.then(|| waiting_admin(k)),
    };
    let read = Button::new(t!("Ver conexões (root)", "View connections (root)"))
        .disabled(busy)
        .on_press(act(id, |form, waker| {
            form.start(
                waker,
                t!("Lendo conexões…", "Reading connections…"),
                || Ok(Task::Connections(samba::samba_connections())),
            );
        }))
        .build(k)
        .key("share-connections");
    Dialog::new("share-sheet", t!("Status do Samba", "Samba status"))
        .width(560.0)
        .child(col().w_full().gap(12.0).children(rows).children(found))
        .footer(footer([read, close_button(k, id, t!("Fechar", "Close"))]))
}

fn waiting_admin(k: &Kit) -> El {
    waiting(
        k,
        t!(
            "Aguardando a autenticação de administrador…",
            "Waiting for administrator authentication…"
        ),
    )
}
