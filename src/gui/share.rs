//! Aba "Compartilhar" das Propriedades de pasta: compartilhamento Samba (usershare) na rede
//! local, com as mesmas funções da aba Compartilhar do Dolphin.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Align, Layout, RichText};

use super::icons as I;
use crate::fluent;
use crate::platform::samba::{self, PermissionIssue, ShareAccess, UserShare};

fn access_labels() -> [&'static str; 4] {
    [t!("Sem acesso definido", "No access set"), t!("Somente leitura", "Read only"), t!("Controle total", "Full control"), t!("Negado", "Denied")]
}
const ACCESS_W: f32 = 200.0;

fn access_index(a: ShareAccess) -> usize {
    match a {
        ShareAccess::None => 0,
        ShareAccess::Read => 1,
        ShareAccess::Full => 2,
        ShareAccess::Deny => 3,
    }
}

fn access_from(i: usize) -> ShareAccess {
    match i {
        1 => ShareAccess::Read,
        2 => ShareAccess::Full,
        3 => ShareAccess::Deny,
        _ => ShareAccess::None,
    }
}

enum Task {
    FixPerms(Result<(), String>),
    Password(Result<(), String>),
    Connections(Result<String, String>),
    /// Preparo do Samba neste computador; `apply_after` aplica o formulário em seguida.
    Setup { result: Result<(), String>, apply_after: bool },
}

enum Dialog {
    None,
    Addresses(Vec<(String, String)>),
    Password { user: String, pw: String, confirm: String, error: Option<String> },
    Status { rows: Vec<(String, String, bool)>, connections: Option<Result<String, String>> },
}

pub struct ShareForm {
    path: PathBuf,
    original: Option<UserShare>,
    enabled: bool,
    name: String,
    guest_ok: bool,
    /// (principal, índice em `access_labels`)
    rows: Vec<(String, usize)>,
    me: String,
    issues: Vec<PermissionIssue>,
    /// O que falta neste computador para compartilhar (Samba, grupo, serviço); vazio = pronto.
    setup: Vec<String>,
    error: Option<String>,
    notice: Option<String>,
    busy: Option<(Receiver<Task>, &'static str)>,
    dialog: Dialog,
}

impl ShareForm {
    pub fn load(path: &Path) -> Self {
        let me = samba::current_user();
        let mut f = Self {
            path: path.to_path_buf(),
            original: None,
            enabled: false,
            name: String::new(),
            guest_ok: false,
            rows: Vec::new(),
            me,
            issues: Vec::new(),
            setup: Vec::new(),
            error: None,
            notice: None,
            busy: None,
            dialog: Dialog::None,
        };
        f.reload();
        f
    }

    fn reload(&mut self) {
        let found = samba::share_for_path(&self.path);
        let (share, err) = match found {
            Ok(s) => (s, None),
            Err(e) => (None, Some(e)),
        };
        self.setup = samba::setup_problems();
        // Enquanto o computador não está preparado, o aviso de preparo já explica a falha.
        self.error = err.filter(|_| self.setup.is_empty());
        let mut users = samba::local_users();
        if !self.me.is_empty() && !users.contains(&self.me) {
            users.push(self.me.clone());
        }
        let mut rows: Vec<(String, usize)> = std::iter::once("Everyone".to_string())
            .chain(users)
            .map(|u| (u, 0))
            .collect();
        match &share {
            Some(s) => {
                self.enabled = true;
                self.name = s.name.clone();
                self.guest_ok = s.guest_ok;
                for (who, acc) in &s.acl {
                    match rows.iter_mut().find(|(u, _)| u.eq_ignore_ascii_case(who)) {
                        Some(r) => r.1 = access_index(*acc),
                        None => rows.push((who.clone(), access_index(*acc))),
                    }
                }
            }
            None => {
                // Padrão do Dolphin: todos leem, o dono tem controle total.
                self.enabled = false;
                self.name = default_name(&self.path);
                self.guest_ok = false;
                for r in rows.iter_mut() {
                    if r.0 == "Everyone" {
                        r.1 = 1;
                    } else if r.0 == self.me {
                        r.1 = 2;
                    }
                }
            }
        }
        self.rows = rows;
        self.original = share;
        self.issues = samba::permission_issues(&self.path);
    }

    pub fn open_status(&mut self) {
        self.dialog = Dialog::Status { rows: samba::samba_status(), connections: None };
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    fn wanted(&self) -> UserShare {
        UserShare {
            name: self.name.trim().to_string(),
            path: self.original.as_ref().map(|o| o.path.clone()).unwrap_or_else(|| self.path.clone()),
            comment: self.original.as_ref().map(|o| o.comment.clone()).unwrap_or_default(),
            acl: self
                .rows
                .iter()
                .filter(|(_, a)| *a != 0)
                .map(|(u, a)| (u.clone(), access_from(*a)))
                .collect(),
            guest_ok: self.guest_ok,
        }
    }

    fn dirty(&self) -> bool {
        match (&self.original, self.enabled) {
            (None, false) => false,
            (None, true) | (Some(_), false) => true,
            (Some(o), true) => {
                let w = self.wanted();
                let mut a = o.acl.clone();
                let mut b = w.acl.clone();
                let key = |x: &(String, ShareAccess)| (x.0.to_lowercase(), x.1 as u8);
                a.sort_by_key(key);
                b.sort_by_key(key);
                o.name != w.name || o.guest_ok != w.guest_ok || a.len() != b.len() || a.iter().zip(&b).any(|(x, y)| !x.0.eq_ignore_ascii_case(&y.0) || x.1 != y.1)
            }
        }
    }

    /// Instala e configura o que falta (uma autenticação de administrador), em segundo plano.
    fn start_setup(&mut self, apply_after: bool) {
        self.error = None;
        self.start(t!("Preparando o compartilhamento neste computador…", "Preparing sharing on this computer…"), move || Task::Setup { result: samba::run_setup(), apply_after });
    }

    fn apply(&mut self) {
        if !self.setup.is_empty() {
            self.start_setup(true);
            return;
        }
        let res = if self.enabled {
            let w = self.wanted();
            samba::apply_share(&w, self.original.as_ref().map(|o| o.name.as_str()))
        } else if let Some(o) = &self.original {
            samba::remove_share(&o.name)
        } else {
            Ok(())
        };
        match res {
            Ok(()) => {
                let msg = if self.enabled {
                    tf!("Pasta compartilhada como “{}”.", "Folder shared as “{}”.", self.name.trim())
                } else {
                    t!("Compartilhamento removido.", "Share removed.").to_string()
                };
                self.reload();
                self.notice = Some(msg);
            }
            Err(e) => {
                self.notice = None;
                self.error = Some(e);
            }
        }
    }

    fn start(&mut self, label: &'static str, job: impl FnOnce() -> Task + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.busy = Some((rx, label));
    }

    fn poll(&mut self) {
        let Some((rx, _)) = &self.busy else { return };
        let msg = match rx.try_recv() {
            Ok(m) => m,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.busy = None;
                return;
            }
        };
        self.busy = None;
        match msg {
            Task::FixPerms(r) => match r {
                Ok(()) => {
                    self.issues = samba::permission_issues(&self.path);
                    self.error = None;
                    self.notice = Some(t!("Permissões corrigidas.", "Permissions fixed.").into());
                }
                Err(e) => self.error = Some(e),
            },
            Task::Password(r) => match r {
                Ok(()) => {
                    self.dialog = Dialog::None;
                    self.error = None;
                    self.notice = Some(t!("Senha do Samba definida.", "Samba password set.").into());
                }
                Err(e) => {
                    if let Dialog::Password { error, .. } = &mut self.dialog {
                        *error = Some(e);
                    } else {
                        self.error = Some(e);
                    }
                }
            },
            Task::Setup { result, apply_after } => match result {
                Ok(()) => {
                    self.setup = samba::setup_problems();
                    if !self.setup.is_empty() {
                        self.error = Some(tf!("O preparo terminou, mas ainda falta: {}.", "The setup finished, but this is still needed: {}.", self.setup.join("; ")));
                    } else if apply_after {
                        self.apply();
                    } else {
                        self.reload();
                        self.notice = Some(t!("Este computador está pronto para compartilhar pastas.", "This computer is ready to share folders.").into());
                    }
                }
                Err(e) => self.error = Some(e),
            },
            Task::Connections(r) => {
                if let Dialog::Status { connections, .. } = &mut self.dialog {
                    *connections = Some(r);
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        let p = fluent::pal();
        let busy = self.busy.is_some();

        if let Some(e) = self.error.clone()
            && fluent::info_bar(ui, fluent::Severity::Error, t!("Não foi possível concluir", "Could not complete"), &e, true)
        {
            self.error = None;
        }
        if let Some(n) = self.notice.clone()
            && fluent::info_bar(ui, fluent::Severity::Success, t!("Pronto", "Done"), &n, true)
        {
            self.notice = None;
        }
        if !self.setup.is_empty() {
            fluent::info_bar(
                ui,
                fluent::Severity::Warning,
                t!("Este computador ainda não está pronto para compartilhar", "This computer is not ready to share yet"),
                &tf!(
                    "Falta {}. Ao aplicar, isso é feito automaticamente: pede a senha de administrador uma vez e libera o Samba no firewall, se houver um ativo.", "Still needed: {}. When you apply, this is done automatically: it asks for the administrator password once and allows Samba through the firewall, if one is active.",
                    self.setup.join("; ")
                ),
                false,
            );
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if fluent::enabled_if(ui, !busy, |ui| fluent::button(ui, fluent::BtnKind::Standard, Some(I::KEY), t!("Preparar agora (root)", "Prepare now (root)"))).clicked() {
                        self.start_setup(false);
                    }
                });
            });
            ui.add_space(fluent::SP_S);
        }
        if self.enabled && !self.issues.is_empty() {
            let list: Vec<String> = self.issues.iter().take(4).map(|i| i.path.to_string_lossy().into_owned()).collect();
            let more = if self.issues.len() > 4 { tf!(" e mais {}", " and {} more", self.issues.len() - 4) } else { String::new() };
            fluent::info_bar(
                ui,
                fluent::Severity::Warning,
                t!("Esta pasta necessita permissões extras para o compartilhamento funcionar", "This folder needs extra permissions for sharing to work"),
                &tf!("Outros usuários e convidados precisam poder entrar em: {}{more}.", "Other users and guests need to be able to enter: {}{more}.", list.join(", ")),
                false,
            );
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let needs_root = self.issues.iter().any(|i| !i.owned_by_me);
                    let label = if needs_root { t!("Corrigir permissões (root)", "Fix permissions (root)") } else { t!("Corrigir permissões", "Fix permissions") };
                    if fluent::enabled_if(ui, !busy, |ui| fluent::button(ui, fluent::BtnKind::Standard, Some(I::KEY), label)).clicked() {
                        let issues = self.issues.clone();
                        self.start(t!("Corrigindo permissões…", "Fixing permissions…"), move || Task::FixPerms(samba::fix_permissions(&issues)));
                    }
                });
            });
            ui.add_space(8.0);
        }

        fluent::checkbox(ui, &mut self.enabled, t!("Compartilhar esta pasta com outros computadores na rede local", "Share this folder with other computers on the local network"));
        ui.add_space(8.0);

        let enabled = self.enabled;
        fluent::enabled_if(ui, enabled, |ui| {
            fluent::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(fluent::body(t!("Nome", "Name")));
                    ui.add_space(fluent::SP_S);
                    let btn_w = 150.0;
                    let w = (ui.available_width() - btn_w - fluent::SP_S).max(120.0);
                    fluent::text_box(ui, &mut self.name, t!("Nome do compartilhamento", "Share name"), w);
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::LINK), t!("Ver endereços", "View addresses")).clicked() {
                        self.dialog = Dialog::Addresses(samba::share_addresses(self.name.trim()));
                    }
                });
                if let Err(e) = samba::validate_share_name(&self.name) {
                    ui.label(RichText::new(e).size(12.0).color(p.critical));
                }
                ui.add_space(4.0);
                fluent::checkbox(ui, &mut self.guest_ok, t!("Permitir que convidados se conectem", "Allow guests to connect"));
                ui.add_space(8.0);
                fluent::divider(ui);
                ui.add_space(4.0);
                ui.label(fluent::caption(t!("Permissões de acesso", "Access permissions")));
                ui.add_space(4.0);
                let me = self.me.clone();
                let mut open_pw = false;
                for (i, (who, acc)) in self.rows.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(fluent::CONTROL_H + 4.0);
                        let shown = if who == "Everyone" { t!("Todos (Everyone)", "Everyone") } else { who.as_str() };
                        let icon = if who == "Everyone" { I::GLOBE } else { I::USER };
                        // Rótulo com largura fixa: o resto da linha (senha + acesso) vem da direita.
                        let label_w = (ui.available_width() - ACCESS_W - 170.0).max(120.0);
                        ui.allocate_ui_with_layout(egui::vec2(label_w, fluent::CONTROL_H), Layout::left_to_right(Align::Center), |ui| {
                            ui.set_width(label_w);
                            ui.label(fluent::icon_text(icon, 16.0).color(p.text_secondary));
                            ui.add(egui::Label::new(fluent::body(shown)).truncate());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            fluent::combo_box(ui, &format!("share-acc-{i}"), acc, &access_labels(), ACCESS_W);
                            if *who == me && fluent::button(ui, fluent::BtnKind::Standard, Some(I::LOCK), t!("Alterar senha…", "Change password…")).clicked() {
                                open_pw = true;
                            }
                        });
                    });
                }
                if open_pw {
                    self.dialog = Dialog::Password { user: me, pw: String::new(), confirm: String::new(), error: None };
                }
            });
        });

        ui.add_space(8.0);
        let w = ui.available_width();
        if fluent::button_sized(ui, fluent::BtnKind::Standard, Some(I::INFO), t!("Mostrar o status do Samba", "Show Samba status"), w).clicked() {
            self.open_status();
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let valid = !self.enabled || samba::validate_share_name(&self.name).is_ok();
                let can = self.dirty() && valid && !busy;
                if fluent::enabled_if(ui, can, |ui| fluent::button(ui, fluent::BtnKind::Accent, Some(I::CHECK), t!("Aplicar", "Apply"))).clicked() {
                    self.apply();
                }
                if fluent::enabled_if(ui, self.dirty() && !busy, |ui| fluent::button(ui, fluent::BtnKind::Standard, None, t!("Desfazer", "Undo"))).clicked() {
                    self.reload();
                }
            });
        });
        if let Some((_, label)) = &self.busy {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                fluent::progress_ring(ui, None, 16.0);
                ui.label(fluent::caption(*label));
            });
        }

        self.dialogs(ui.ctx());
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let p = fluent::pal();
        let busy = self.busy.is_some();
        let mut close = false;
        let mut start_pw: Option<(String, String)> = None;
        let mut start_conn = false;
        match &mut self.dialog {
            Dialog::None => {}
            Dialog::Addresses(addrs) => {
                let r = fluent::content_dialog(ctx, t!("Endereços do compartilhamento", "Share addresses"), None, None, t!("Fechar", "Close"), fluent::DialogResult::Close, |ui| {
                    ui.label(fluent::caption(t!("Use um destes endereços em outro computador da rede:", "Use one of these addresses on another computer on the network:")));
                    ui.add_space(8.0);
                    for (label, addr) in addrs.iter() {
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
                });
                close = r.is_some();
            }
            Dialog::Password { user, pw, confirm, error } => {
                let title = tf!("Senha do Samba de {user}", "Samba password for {user}");
                let mut submit = false;
                let r = fluent::content_dialog(ctx, &title, Some(t!("Definir senha", "Set password")), None, t!("Cancelar", "Cancel"), fluent::DialogResult::Primary, |ui| {
                    ui.label(fluent::caption(t!("Outros computadores usam esta senha para entrar no compartilhamento. Ela é separada da senha de login. Pede a senha de administrador.", "Other computers use this password to access the share. It is separate from the login password. Asks for the administrator password.")));
                    ui.add_space(8.0);
                    ui.label(fluent::body(t!("Nova senha", "New password")));
                    let w = ui.available_width();
                    fluent::text_field(ui, egui::TextEdit::singleline(pw).password(true).desired_width(w));
                    ui.add_space(6.0);
                    ui.label(fluent::body(t!("Confirmar senha", "Confirm password")));
                    let r = fluent::text_field(ui, egui::TextEdit::singleline(confirm).password(true).desired_width(w));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    if let Some(e) = error.as_ref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(e).size(12.0).color(p.critical));
                    }
                    if busy {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            fluent::progress_ring(ui, None, 16.0);
                            ui.label(fluent::caption(t!("Aguardando a autenticação de administrador…", "Waiting for administrator authentication…")));
                        });
                    }
                });
                match r {
                    Some(fluent::DialogResult::Primary) => submit = true,
                    Some(_) => close = true,
                    None => {}
                }
                if submit && !busy {
                    if pw.is_empty() {
                        *error = Some(t!("Informe a senha.", "Enter the password.").into());
                    } else if pw != confirm {
                        *error = Some(t!("As senhas não conferem.", "The passwords do not match.").into());
                    } else {
                        *error = None;
                        start_pw = Some((user.clone(), pw.clone()));
                    }
                }
            }
            Dialog::Status { rows, connections } => {
                let r = fluent::content_dialog(ctx, t!("Status do Samba", "Samba status"), Some(t!("Ver conexões (root)", "View connections (root)")), None, t!("Fechar", "Close"), fluent::DialogResult::Close, |ui| {
                    for (label, value, ok) in rows.iter() {
                        ui.horizontal_top(|ui| {
                            let (icon, col) = if *ok { (I::CHECK_CIRCLE, p.success) } else { (I::WARNING, p.caution) };
                            ui.label(fluent::icon_text(icon, 16.0).color(col));
                            ui.add_sized([210.0, 20.0], egui::Label::new(fluent::caption(label)));
                            ui.add(egui::Label::new(fluent::body(value)).wrap());
                        });
                    }
                    match connections {
                        Some(Ok(t)) => {
                            ui.add_space(8.0);
                            ui.label(fluent::body_strong(t!("Conexões ativas", "Active connections")));
                            ui.add(egui::Label::new(RichText::new(if t.is_empty() { t!("Nenhuma.", "None.") } else { t.as_str() }).monospace().size(11.0)).wrap());
                        }
                        Some(Err(e)) => {
                            ui.add_space(8.0);
                            ui.label(RichText::new(e.as_str()).size(12.0).color(p.critical));
                        }
                        None if busy => {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                fluent::progress_ring(ui, None, 16.0);
                                ui.label(fluent::caption(t!("Aguardando a autenticação de administrador…", "Waiting for administrator authentication…")));
                            });
                        }
                        None => {}
                    }
                });
                match r {
                    Some(fluent::DialogResult::Primary) => start_conn = !busy,
                    Some(_) => close = true,
                    None => {}
                }
            }
        }
        if close {
            self.dialog = Dialog::None;
        }
        if let Some((user, pw)) = start_pw {
            self.start(t!("Definindo a senha do Samba…", "Setting the Samba password…"), move || Task::Password(samba::set_samba_password(&user, &pw)));
        }
        if start_conn {
            self.start(t!("Lendo conexões…", "Reading connections…"), || Task::Connections(samba::samba_connections()));
        }
    }
}

/// Nome sugerido: o nome da pasta sem caracteres que o Samba não aceita.
fn default_name(path: &Path) -> String {
    let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| t!("Compartilhamento", "Share").into());
    let clean: String = base.chars().filter(|c| !"%<>*?|/\\+=;:\",".contains(*c) && !c.is_control()).take(80).collect();
    if clean.trim().is_empty() { t!("Compartilhamento", "Share").into() } else { clean.trim().to_string() }
}
