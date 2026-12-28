//! Campos da aba: avisos, nome, convidados e acesso de cada usuário.
use kit_rune::overlays::select_field;
use kit_rune::prelude::*;
use kit_rune::rune::Key;
use kit_rune::rune_kit::{Callout, Select, SelectOption};

use super::dialogs::{PASSWORD, PasswordForm, Sheet};
use super::{AccessRow, EVERYONE, ShareForm, Task, act};
use crate::gui::app::GtApp;
use crate::gui::icons;
use crate::gui::properties::{divider, heading};
use crate::platform::samba::{self, ShareAccess};

const ACCESS_W: f32 = 200.0;

/// Os acessos que a pessoa escolhe, com o nome que cada um tem na lista.
fn access_options() -> [(ShareAccess, &'static str); 4] {
    [
        (
            ShareAccess::None,
            t!("Sem acesso definido", "No access set"),
        ),
        (ShareAccess::Read, t!("Somente leitura", "Read only")),
        (ShareAccess::Full, t!("Controle total", "Full control")),
        (ShareAccess::Deny, t!("Negado", "Denied")),
    ]
}

impl ShareForm {
    pub(super) fn fields(&self, k: &Kit, id: u64, popups: &mut Vec<El>) -> El {
        let busy = self.busy.is_some();
        let setup = (!self.setup.is_empty()).then(|| self.setup_notice(k, id));
        let issues =
            (self.enabled && !self.issues.is_empty()).then(|| self.permissions_notice(k, id));
        let share = crate::gui::controls::checkbox(k, self.enabled)
            .label(t!(
                "Compartilhar esta pasta com outros computadores na rede local",
                "Share this folder with other computers on the local network"
            ))
            .wrap()
            .disabled(busy)
            .on_toggle(act(id, |form, _| form.enabled = !form.enabled))
            .build(k)
            .key("share-enabled");
        let status = Button::new(t!("Mostrar o status do Samba", "Show Samba status"))
            .icon(&icon::INFO)
            .disabled(busy)
            .on_press(act(id, |form, waker| {
                form.start(
                    waker,
                    t!("Consultando o Samba…", "Checking Samba…"),
                    || Ok(Task::Status(samba::samba_status())),
                );
            }))
            .build(k)
            .key("share-status");
        col()
            .w_full()
            .gap(16.0)
            .children(setup)
            .children(issues)
            .child(share)
            .child(self.name_and_guests(k, id).key("share-details"))
            .child(divider(k).key("share-divider"))
            .child(self.access_rows(k, id, popups).key("share-access"))
            .child(row().key("share-status-row").child(status))
    }

    /// Os campos do compartilhamento só mudam com ele ligado e sem nada em andamento.
    fn locked(&self) -> bool {
        !self.enabled || self.busy.is_some()
    }

    /// O que falta neste computador, com o botão para preparar.
    fn setup_notice(&self, k: &Kit, id: u64) -> El {
        let missing = tf!(
            "Falta {}. Ao aplicar, isso é feito automaticamente: pede a senha de administrador uma vez e libera o Samba no firewall, se houver um ativo.",
            "Still needed: {}. When you apply, this is done automatically: it asks for the administrator password once and allows Samba through the firewall, if one is active.",
            self.setup.join("; ")
        );
        let prepare = Button::new(t!("Preparar agora (root)", "Prepare now (root)"))
            .icon(&icons::KEY)
            .disabled(self.busy.is_some())
            .on_press(act(id, |form, waker| form.start_setup(waker, false)))
            .build(k)
            .key("share-setup");
        Callout::warning()
            .title(t!(
                "Este computador ainda não está pronto para compartilhar",
                "This computer is not ready to share yet"
            ))
            .description(missing)
            .action(prepare)
            .build(k)
            .key("share-setup-notice")
    }

    /// Pastas em que os outros usuários não conseguem entrar, com o botão para corrigir.
    fn permissions_notice(&self, k: &Kit, id: u64) -> El {
        let shown = self.issues.iter().take(4);
        let list: Vec<_> = shown.map(|i| i.path.to_string_lossy()).collect();
        let more = if self.issues.len() > 4 {
            tf!(" e mais {}", " and {} more", self.issues.len() - 4)
        } else {
            String::new()
        };
        let label = if self.issues.iter().any(|i| !i.owned_by_me) {
            t!("Corrigir permissões (root)", "Fix permissions (root)")
        } else {
            t!("Corrigir permissões", "Fix permissions")
        };
        let fix = Button::new(label)
            .icon(&icons::KEY)
            .disabled(self.busy.is_some())
            .on_press(act(id, |form, waker| {
                let issues = form.issues.clone();
                let path = form.path.clone();
                form.start(
                    waker,
                    t!("Corrigindo permissões…", "Fixing permissions…"),
                    move || {
                        samba::fix_permissions(&issues)?;
                        Ok(Task::Permissions(samba::permission_issues(&path)))
                    },
                );
            }))
            .build(k)
            .key("share-permissions");
        Callout::warning()
            .title(t!(
                "Esta pasta necessita permissões extras para o compartilhamento funcionar",
                "This folder needs extra permissions for sharing to work"
            ))
            .description(tf!(
                "Outros usuários e convidados precisam poder entrar em: {}{more}.",
                "Other users and guests need to be able to enter: {}{more}.",
                list.join(", ")
            ))
            .wrap_anywhere()
            .action(fix)
            .build(k)
            .key("share-permissions-notice")
    }

    fn name_and_guests(&self, k: &Kit, id: u64) -> El {
        let locked = self.locked();
        let error = samba::validate_share_name(&self.name.text).err();
        let input = TextInput::new(&self.name)
            .label(t!("Nome do compartilhamento", "Share name"))
            .placeholder(t!("Nome do compartilhamento", "Share name"))
            .width(None)
            .invalid(error.is_some())
            .disabled(locked)
            .on_edit_opt(move |s: &mut GtApp| Some(&mut s.properties.share_form(id)?.name))
            // O primeiro Esc sai do campo; sem isto ele fecharia a janela com o nome digitado.
            .on_key_preview(move |s: &mut GtApp, ev, _| {
                let leave = ev.key == Key::Escape;
                if leave {
                    s.properties.focus_window(id);
                }
                leave
            })
            .build(k)
            .key("share-name");
        let addresses = Button::new(t!("Ver endereços", "View addresses"))
            .icon(&icon::LINK)
            .disabled(locked)
            .on_press(act(id, |form, waker| {
                let name = form.share_name().to_owned();
                form.start(
                    waker,
                    t!("Lendo endereços…", "Reading addresses…"),
                    move || Ok(Task::Addresses(samba::share_addresses(&name))),
                );
            }))
            .build(k)
            .key("share-addresses");
        let name = Field::new()
            .label(t!("Nome", "Name"))
            .error_opt(error)
            .control(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(col().grow(1.0).min_w(0.0).child(input))
                    .child(addresses),
            )
            .build(k);
        let guests = crate::gui::controls::checkbox(k, self.guest_ok)
            .label(t!(
                "Permitir que convidados se conectem",
                "Allow guests to connect"
            ))
            .wrap()
            .disabled(locked)
            .on_toggle(act(id, |form, _| form.guest_ok = !form.guest_ok))
            .build(k)
            .key("share-guests");
        col().w_full().gap(12.0).child(name).child(guests)
    }

    fn access_rows(&self, k: &Kit, id: u64, popups: &mut Vec<El>) -> El {
        let title = t!("Permissões de acesso", "Access permissions");
        let rows = self.rows.iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(i, row)| self.access_row(k, id, i, row, popups))
            .collect();
        col().w_full().gap(8.0).child(heading(title)).children(rows)
    }

    fn access_row(&self, k: &Kit, id: u64, i: usize, who: &AccessRow, popups: &mut Vec<El>) -> El {
        let locked = self.locked();
        let everyone = who.user == EVERYONE;
        let shown = if everyone {
            t!("Todos (Everyone)", "Everyone")
        } else {
            who.user.as_str()
        };
        let glyph = if everyone { &icon::GLOBE } else { &icon::USER };
        let password = (who.user == self.me).then(|| {
            Button::new(t!("Alterar senha…", "Change password…"))
                .icon(&icon::LOCK)
                .disabled(locked)
                .on_press(move |s: &mut GtApp| {
                    if let Some(form) = s.properties.share_form(id) {
                        form.sheet = Sheet::Password(Box::new(PasswordForm::new(form.me.clone())));
                        s.focus = Some(PASSWORD);
                    }
                })
                .build(k)
                .key("share-password-open")
        });
        let options = access_options();
        let current = options
            .iter()
            .position(|(access, _)| *access == who.selected);
        let current = current.unwrap_or_default().to_string();
        let choices = options.iter().enumerate();
        let choices = choices.map(|(at, (_, label))| SelectOption::new(at.to_string(), *label));
        let access = Select::options(format!("share-access-{id}-{i}"), choices)
            .label(tf!("Acesso de {shown}", "Access for {shown}"))
            .current(Some(&current))
            .disabled(locked)
            .open(self.picking == Some(i))
            .on_toggle(act(id, move |form, _| {
                form.picking = (form.picking != Some(i)).then_some(i);
            }))
            .on_close(act(id, |form, _| form.picking = None))
            .on_choose(move |s: &mut GtApp, chosen, _| {
                let Some(form) = s.properties.share_form(id) else {
                    return;
                };
                form.picking = None;
                let chosen = chosen.parse().ok().and_then(|at: usize| options.get(at));
                if let (Some((access, _)), Some(row)) = (chosen, form.rows.get_mut(i)) {
                    row.selected = *access;
                }
            });
        let who = row()
            .grow(1.0)
            .min_w(140.0)
            .gap(8.0)
            .items_center()
            .child(icon(glyph, 16.0).color(k.c.text_muted).a11y_hidden())
            .child(text(shown).selectable(true).font(k.ty.ui).truncate());
        let controls = row()
            .gap(8.0)
            .items_center()
            .children(password)
            .child(col().w(ACCESS_W).child(select_field(access, k, popups)));
        row()
            .w_full()
            .gaps(8.0, 8.0)
            .flex_wrap()
            .items_center()
            .justify_end()
            .child(who)
            .child(controls)
    }
}
