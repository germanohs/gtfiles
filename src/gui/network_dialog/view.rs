//! O que o diálogo "Conectar a servidor" mostra.
use kit_rune::prelude::*;
use kit_rune::rune::{Icon, ScrollSpec};
use kit_rune::rune_kit::{Checkbox, ListRow, ScrollBar, Select, SelectOption, Spinner};
use kit_rune::theme;

use super::{DOMAIN, HOST, NAME, NetworkForm, PASSWORD, PORT, SHARE, USER};
use crate::core::network_models::NetworkProtocol;
use crate::gui::app::GtApp;
use crate::gui::background::Request;
use crate::gui::icons;

/// Altura máxima das listas de computadores e de compartilhamentos; o resto rola.
const LIST_H: f32 = 132.0;
/// O respiro lateral dos diálogos do kit.
const MARGIN: f32 = 20.0;
/// A rolagem começa no topo.
const TOP: ScrollSpec = ScrollSpec {
    stick_bottom: false,
};

type Access = fn(&mut NetworkForm) -> &mut TextEdit;

/// Ação sobre o formulário, se ele ainda estiver aberto.
fn on_form(change: impl Fn(&mut NetworkForm) + 'static) -> impl Fn(&mut GtApp) + 'static {
    move |s| {
        if let Some(form) = &mut s.network {
            change(form);
        }
    }
}

impl GtApp {
    pub(in crate::gui) fn network_window(&self, k: &Kit, layer: &mut Vec<El>) {
        let Some(form) = &self.network else {
            return;
        };
        // A lista do protocolo entra depois, por cima do diálogo.
        let mut above = Vec::new();
        let footer = row()
            .gap(8.0)
            .flex_wrap()
            .justify_end()
            .child(
                Button::new(t!("Cancelar", "Cancel"))
                    .on_press(|s: &mut GtApp| s.close_network())
                    .build(k)
                    .key("net-cancel"),
            )
            .child(
                primary(k, t!("Conectar", "Connect"))
                    .on_press(|s: &mut GtApp| s.connect_server())
                    .build(k)
                    .key("net-connect"),
            );
        let shown = Dialog::new("network", t!("Conectar a servidor", "Connect to server"))
            .open(true)
            .width(560.0)
            .fit()
            .child(
                // O `body_scrollable` do diálogo não mostra a barra, e aqui sobra conteúdo.
                form.body(k, &mut above)
                    .key("net-body")
                    .px(MARGIN)
                    .pb(MARGIN)
                    .scroll(TOP)
                    .scroll_bar_styled(theme::scroll_bar(k))
                    .w_full()
                    .shrink()
                    .min_h(0.0),
            )
            .footer(footer)
            // O segundo clique de um clique duplo que abriu o diálogo cai fora dele.
            .click_outside(false)
            .on_close(|s: &mut GtApp| s.close_network());
        dialog(shown, k, layer);
        layer.append(&mut above);
    }
}

impl NetworkForm {
    fn body(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let smb = self.protocol == NetworkProtocol::Smb;
        let optional = t!("Opcional", "Optional");
        let port = self.text_field(k, PORT, t!("Porta", "Port"), t!("padrão", "default"));
        let user = self.text_field(k, USER, t!("Usuário", "Username"), optional);
        let password = self.text_field(
            k,
            PASSWORD,
            t!("Senha", "Password"),
            t!("Não é salva em disco", "Not saved to disk"),
        );
        let mut body = col()
            .w_full()
            .gap(16.0)
            .child(
                pair("net-address")
                    .child(self.protocol_field(k, layer).grow(3.0).min_w(220.0))
                    .child(port.grow(1.0).min_w(120.0)),
            )
            .child(self.server_field(k))
            .child(self.share_field(k, smb))
            .child(
                pair("net-login")
                    .child(user.grow(1.0).min_w(180.0))
                    .child(password.grow(1.0).min_w(180.0)),
            );
        if smb {
            body = body.child(self.text_field(
                k,
                DOMAIN,
                t!("Domínio", "Domain"),
                t!("Opcional (ex.: WORKGROUP)", "Optional (e.g. WORKGROUP)"),
            ));
        }
        if smb && cfg!(target_os = "linux") {
            body = body.child(check(
                k,
                "net-cifs",
                t!(
                    "Preferir a montagem CIFS do kernel (mais rápida)",
                    "Prefer the kernel CIFS mount (faster)"
                ),
                self.kernel_cifs,
                |form| form.kernel_cifs = !form.kernel_cifs,
            ));
        }
        body = body.child(check(
            k,
            "net-save",
            t!(
                "Salvar atalho na barra lateral",
                "Save shortcut in the sidebar"
            ),
            self.save,
            |form| form.save = !form.save,
        ));
        if self.save {
            let label = t!("Nome do atalho", "Shortcut name");
            body = body.child(self.text_field(k, NAME, label, optional));
        }
        if cfg!(target_os = "linux") {
            let how = t!(
                "Usa KIO-FUSE, GVFS, CIFS/NFS do kernel ou sshfs — o melhor disponível.",
                "Uses KIO-FUSE, GVFS, kernel CIFS/NFS or sshfs — the best available."
            );
            body = body.child(note(k, how).key("net-note"));
        }
        body
    }

    /// O campo `key` e quem o altera.
    fn edit_of(&self, key: &str) -> (&TextEdit, Access) {
        match key {
            HOST => (&self.host, |f| &mut f.host),
            PORT => (&self.port, |f| &mut f.port),
            SHARE => (&self.share, |f| &mut f.share),
            USER => (&self.user, |f| &mut f.user),
            PASSWORD => (&self.password, |f| &mut f.password),
            DOMAIN => (&self.domain, |f| &mut f.domain),
            _ => (&self.name, |f| &mut f.name),
        }
    }

    fn error_of(&self, key: &str) -> Option<&str> {
        let (field, error) = self.error.as_ref()?;
        (*field == key).then_some(error.as_str())
    }

    /// A caixa de texto do campo `key`. Enter em qualquer uma conecta.
    fn input(&self, k: &Kit, key: &'static str, label: &str, hint: &str) -> El {
        let (value, access) = self.edit_of(key);
        let mut input = TextInput::new(value)
            .label(label)
            .placeholder(hint)
            .invalid(self.error_of(key).is_some())
            .width(None)
            .on_edit_opt(move |s: &mut GtApp| s.network.as_mut().map(access))
            .on_change(move |s: &mut GtApp, _: &mut Tx| {
                on_form(move |form| {
                    form.error = None;
                    if key == HOST {
                        form.host_changed();
                    }
                })(s);
            })
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.connect_server());
        if key == PASSWORD {
            input = input.secure();
        }
        input.build(k).key(key)
    }

    /// Rótulo em cima do controle e, embaixo, o erro do campo `key`.
    fn field(&self, k: &Kit, key: &str, label: &str, control: El) -> El {
        Field::new()
            .label(label)
            .error_opt(self.error_of(key))
            .control(control)
            .build(k)
            .key(format!("{key}-field"))
    }

    fn text_field(&self, k: &Kit, key: &'static str, label: &str, hint: &str) -> El {
        self.field(k, key, label, self.input(k, key, label, hint))
    }

    fn protocol_field(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let label = t!("Protocolo", "Protocol");
        let options = NetworkProtocol::ALL
            .iter()
            .map(|p| SelectOption::new(p.scheme(), p.label()));
        let select = Select::options("net-protocol", options)
            .label(label)
            .current(Some(self.protocol.scheme()))
            .open(self.protocol_open)
            .on_toggle(on_form(|form| form.protocol_open = !form.protocol_open))
            .on_close(on_form(|form| form.protocol_open = false))
            .on_choose(|s: &mut GtApp, id, _| {
                let picked = NetworkProtocol::ALL.iter().find(|p| p.scheme() == id);
                if let (Some(form), Some(&protocol)) = (&mut s.network, picked) {
                    form.protocol = protocol;
                    form.protocol_open = false;
                }
            });
        Field::new()
            .label(label)
            .control(select_field(select, k, layer))
            .build(k)
    }

    /// O servidor, com os computadores achados na rede logo abaixo.
    fn server_field(&self, k: &Kit) -> El {
        let label = t!("Servidor", "Server");
        let hint = t!(
            "Nome, IP ou smb://servidor/pasta",
            "Name, IP or smb://server/folder"
        );
        let input = self.input(k, HOST, label, hint);
        let discover = Button::new(t!(
            "Descobrir na rede local",
            "Discover on the local network"
        ))
        .icon(&icon::GLOBE)
        .disabled(self.discovery.pending())
        .on_press(|s: &mut GtApp| s.discover_servers())
        .build(k)
        .key("net-discover");
        col()
            .key("net-server")
            .w_full()
            .gap(8.0)
            .child(self.field(k, HOST, label, beside(input, discover)))
            .children(self.host_list(k))
    }

    fn host_list(&self, k: &Kit) -> Option<El> {
        let hosts = match &self.discovery {
            Request::Idle => return None,
            Request::Pending(_) => {
                let shown = t!("Procurando computadores…", "Looking for computers…");
                return Some(waiting(k, shown));
            }
            Request::Done(Err(error)) => return Some(failure(k, error)),
            Request::Done(Ok(hosts)) => hosts,
        };
        if hosts.is_empty() {
            return Some(note(
                k,
                if cfg!(target_os = "linux") {
                    t!(
                        "Nenhum computador encontrado (avahi-browse / nmblookup).",
                        "No computers found (avahi-browse / nmblookup)."
                    )
                } else {
                    t!("Nenhum computador encontrado.", "No computers found.")
                },
            ));
        }
        let rows = hosts.iter().enumerate().map(|(i, h)| {
            let badges: Vec<_> = h.protocols.iter().map(|p| p.short_badge()).collect();
            let host = if h.hostname.is_empty() {
                h.address.clone()
            } else {
                h.hostname.clone()
            };
            let protocol = h.protocols.first().copied();
            choice(k, &h.display_name, &icons::COMPUTER_TOWER)
                .key(format!("net-host-{i}"))
                .description(format!("{}   {}", h.address, badges.join(" · ")))
                .on_press(on_form(move |form| form.pick_host(&host, protocol)))
                .build(k)
        });
        let label = t!("Computadores encontrados", "Computers found");
        Some(choices(k, "net-hosts", label, rows))
    }

    /// O compartilhamento ou o caminho. No SMB, com as pastas que o servidor oferece logo abaixo.
    fn share_field(&self, k: &Kit, smb: bool) -> El {
        if !smb {
            let label = t!("Caminho", "Path");
            let hint = t!("ex.: /home/usuario", "e.g. /home/user");
            return self.text_field(k, SHARE, label, hint);
        }
        let label = t!("Compartilhamento", "Share");
        let input = self.input(k, SHARE, label, t!("ex.: Publico", "e.g. Public"));
        let list = Button::new(t!("Listar compartilhamentos", "List shares"))
            .icon(&icon::FOLDER_OPEN)
            .disabled(self.shares.pending() || self.host.text.trim().is_empty())
            .on_press(|s: &mut GtApp| s.list_shares())
            .build(k)
            .key("net-list-shares");
        col()
            .key("net-folder")
            .w_full()
            .gap(8.0)
            .child(self.field(k, SHARE, label, beside(input, list)))
            .children(self.share_list(k))
    }

    fn share_list(&self, k: &Kit) -> Option<El> {
        let shares = match &self.shares {
            Request::Idle => return None,
            Request::Pending(_) => {
                let shown = t!("Listando compartilhamentos…", "Listing shares…");
                return Some(waiting(k, shown));
            }
            Request::Done(Err(error)) => return Some(failure(k, error)),
            Request::Done(Ok(shares)) => shares,
        };
        if shares.is_empty() {
            return Some(note(
                k,
                t!(
                    "Nenhum compartilhamento encontrado neste servidor.",
                    "No shares found on this server."
                ),
            ));
        }
        let rows = shares.iter().enumerate().map(|(i, s)| {
            let name = s.name.clone();
            choice(k, &s.name, &icons::SHARE_NETWORK)
                .key(format!("net-share-{i}"))
                .description(s.comment.as_str())
                .on_press(on_form(move |form| form.share.replace_text(name.as_str())))
                .build(k)
        });
        let label = t!("Compartilhamentos encontrados", "Shares found");
        Some(choices(k, "net-shares", label, rows))
    }
}

/// Dois campos lado a lado, ou um embaixo do outro se não couberem.
fn pair(key: &'static str) -> El {
    row().key(key).w_full().gap(16.0).flex_wrap().items_start()
}

/// A caixa de texto e, ao lado, o botão que ajuda a preenchê-la.
fn beside(input: El, button: El) -> El {
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(input.grow(1.0).min_w(170.0))
        .child(button)
}

/// Uma consulta à rede ainda sem resposta.
fn waiting(k: &Kit, shown: &str) -> El {
    row()
        .gap(8.0)
        .items_center()
        .child(Spinner::new().size(16.0).color(k.c.text_accent).build(k))
        .child(note(k, shown))
}

fn check(k: &Kit, key: &str, label: &str, on: bool, toggle: fn(&mut NetworkForm)) -> El {
    Checkbox::new(on)
        .label(label)
        .wrap()
        .on_toggle(on_form(toggle))
        .build(k)
        .key(key.to_owned())
}

fn note(k: &Kit, shown: &str) -> El {
    text(shown).font(k.ty.small).color(k.c.text_muted).wrap()
}

/// A consulta à rede falhou. O motivo vem do sistema e pode ter várias linhas.
fn failure(k: &Kit, error: &str) -> El {
    text(error)
        .role("alert")
        .font(k.ty.small)
        .color(k.c.danger.fg)
        .wrap_anywhere()
}

fn choice(k: &Kit, title: &str, glyph: &'static Icon) -> ListRow {
    ListRow::new(title).leading(icon(glyph, 16.0).color(k.c.icon_muted))
}

/// Lista curta com rolagem própria, dentro do diálogo.
fn choices(k: &Kit, key: &'static str, label: &str, rows: impl Iterator<Item = El>) -> El {
    col()
        .key(key)
        .role("list")
        .label(label)
        .w_full()
        .padding(4.0)
        .children(rows)
        .scroll(TOP)
        .scroll_bar_styled(theme::scroll_bar(k))
        .w_full()
        .max_h(LIST_H)
        .radius(8.0)
        .border(1.0, k.c.border_base)
}
