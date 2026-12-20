//! Aba "Compartilhar" das Propriedades de pasta: compartilhamento Samba (usershare) na rede
//! local, com as mesmas funções da aba Compartilhar do Dolphin.
use super::background::Request;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Layout, RichText};

use crate::fluent;
use crate::fluent::icon as I;
use crate::platform::samba::{self, PermissionIssue, ShareAccess, UserShare};

fn access_labels() -> [&'static str; 4] {
    [
        t!("Sem acesso definido", "No access set"),
        t!("Somente leitura", "Read only"),
        t!("Controle total", "Full control"),
        t!("Negado", "Denied"),
    ]
}
const ACCESS_W: f32 = 200.0;

const ACCESS: [ShareAccess; 4] = [
    ShareAccess::None,
    ShareAccess::Read,
    ShareAccess::Full,
    ShareAccess::Deny,
];

fn access_index(access: ShareAccess) -> usize {
    ACCESS.iter().position(|&a| a == access).unwrap_or(0)
}

struct Snapshot {
    share: Result<Option<UserShare>, String>,
    setup: Vec<String>,
    me: String,
    users: Vec<String>,
    issues: Vec<PermissionIssue>,
}

impl Snapshot {
    fn read(path: &Path) -> Self {
        Self {
            share: samba::share_for_path(path),
            setup: samba::setup_problems(),
            me: samba::current_user(),
            users: samba::local_users(),
            issues: samba::permission_issues(path),
        }
    }
}

enum Task {
    Loaded(Box<Snapshot>, bool),
    Applied,
    Permissions(Vec<PermissionIssue>),
    Password(Result<(), String>),
    Connections(Result<String, String>),
    Status(Vec<(String, String, bool)>),
    Addresses(Vec<(String, String)>),
    Setup {
        remaining: Vec<String>,
        apply_after: bool,
    },
}

#[derive(Default)]
enum Dialog {
    #[default]
    None,
    Addresses(Vec<(String, String)>),
    Password {
        user: String,
        pw: String,
        confirm: String,
        error: Option<String>,
    },
    Status {
        rows: Vec<(String, String, bool)>,
        connections: Option<Result<String, String>>,
    },
}

struct AccessRow {
    user: String,
    initial: usize,
    selected: usize,
}

impl AccessRow {
    fn new(user: String, access: ShareAccess) -> Self {
        let index = access_index(access);
        Self {
            user,
            initial: index,
            selected: index,
        }
    }
}

#[derive(Default)]
pub struct ShareForm {
    path: PathBuf,
    original: Option<UserShare>,
    enabled: bool,
    name: String,
    guest_ok: bool,
    rows: Vec<AccessRow>,
    me: String,
    issues: Vec<PermissionIssue>,
    /// O que falta neste computador para compartilhar (Samba, grupo, serviço); vazio = pronto.
    setup: Vec<String>,
    error: Option<String>,
    notice: Option<String>,
    busy: Option<(Request<Task>, &'static str)>,
    dialog: Dialog,
}

impl ShareForm {
    pub fn load(ctx: &egui::Context, path: &Path, show_status: bool) -> Self {
        let mut f = Self {
            path: path.to_path_buf(),
            ..Default::default()
        };
        f.reload(ctx, show_status);
        f
    }

    fn reload(&mut self, ctx: &egui::Context, show_status: bool) {
        let path = self.path.clone();
        self.start(
            ctx,
            t!("Lendo compartilhamento…", "Reading share…"),
            move || Ok(Task::Loaded(Box::new(Snapshot::read(&path)), show_status)),
        );
    }

    fn set_snapshot(&mut self, snapshot: Snapshot) {
        let found = snapshot.share;
        let (share, err) = match found {
            Ok(s) => (s, None),
            Err(e) => (None, Some(e)),
        };
        self.setup = snapshot.setup;
        // Enquanto o computador não está preparado, o aviso de preparo já explica a falha.
        self.error = err.filter(|_| self.setup.is_empty());
        self.me = snapshot.me;
        let mut users = snapshot.users;
        if !self.me.is_empty() && !users.contains(&self.me) {
            users.push(self.me.clone());
        }
        let mut rows: Vec<_> = std::iter::once("Everyone".to_string())
            .chain(users)
            .map(|u| AccessRow::new(u, ShareAccess::None))
            .collect();
        match &share {
            Some(s) => {
                self.enabled = true;
                self.name = s.name.clone();
                self.guest_ok = s.guest_ok;
                for (who, acc) in &s.acl {
                    match rows.iter_mut().find(|r| r.user.eq_ignore_ascii_case(who)) {
                        Some(r) => {
                            r.initial = access_index(*acc);
                            r.selected = r.initial;
                        }
                        None => rows.push(AccessRow::new(who.clone(), *acc)),
                    }
                }
            }
            None => {
                // Padrão do Dolphin: todos leem, o dono tem controle total.
                self.enabled = false;
                self.name = default_name(&self.path);
                self.guest_ok = false;
                for r in rows.iter_mut() {
                    if r.user == "Everyone" {
                        r.selected = access_index(ShareAccess::Read);
                    } else if r.user == self.me {
                        r.selected = access_index(ShareAccess::Full);
                    }
                }
            }
        }
        self.rows = rows;
        self.original = share;
        self.issues = snapshot.issues;
    }

    fn open_status(&mut self, ctx: &egui::Context) {
        self.start(
            ctx,
            t!("Consultando o Samba…", "Checking Samba…"),
            || Ok(Task::Status(samba::samba_status())),
        );
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    fn wanted(&self) -> UserShare {
        UserShare {
            name: self.name.trim().to_string(),
            path: self
                .original
                .as_ref()
                .map(|o| o.path.clone())
                .unwrap_or_else(|| self.path.clone()),
            comment: self
                .original
                .as_ref()
                .map(|o| o.comment.clone())
                .unwrap_or_default(),
            acl: self
                .rows
                .iter()
                .filter(|row| row.selected != 0)
                .map(|row| (row.user.clone(), ACCESS[row.selected]))
                .collect(),
            guest_ok: self.guest_ok,
        }
    }

    fn dirty(&self) -> bool {
        match (&self.original, self.enabled) {
            (None, false) => false,
            (None, true) | (Some(_), false) => true,
            (Some(original), true) => {
                original.name != self.name.trim()
                    || original.guest_ok != self.guest_ok
                    || self.rows.iter().any(|row| row.selected != row.initial)
            }
        }
    }

    fn start_setup(&mut self, ctx: &egui::Context, apply_after: bool) {
        self.error = None;
        self.start(
            ctx,
            t!(
                "Preparando o compartilhamento neste computador…",
                "Preparing sharing on this computer…"
            ),
            move || {
                samba::run_setup()?;
                Ok(Task::Setup {
                    remaining: samba::setup_problems(),
                    apply_after,
                })
            },
        );
    }

    fn apply(&mut self, ctx: &egui::Context) {
        if !self.setup.is_empty() {
            self.start_setup(ctx, true);
            return;
        }
        let wanted = self.enabled.then(|| self.wanted());
        let previous = self.original.as_ref().map(|o| o.name.clone());
        self.notice = None;
        self.start(
            ctx,
            t!("Aplicando alterações…", "Applying changes…"),
            move || {
                if let Some(share) = wanted {
                    samba::apply_share(&share, previous.as_deref())?;
                } else if let Some(name) = previous {
                    samba::remove_share(&name)?;
                }
                Ok(Task::Applied)
            },
        );
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        label: &'static str,
        job: impl FnOnce() -> Result<Task, String> + Send + 'static,
    ) {
        if self.busy.is_none() {
            self.busy = Some((Request::start(ctx, job), label));
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let Some((request, _)) = self.busy.as_mut() else {
            return;
        };
        let Some(result) = request.take_result() else {
            return;
        };
        self.busy = None;
        let task = match result {
            Ok(task) => task,
            Err(message) => {
                self.error = Some(message);
                return;
            }
        };
        match task {
            Task::Loaded(snapshot, show_status) => {
                self.set_snapshot(*snapshot);
                if show_status {
                    self.open_status(ctx);
                }
            }
            Task::Applied => {
                self.notice = Some(if self.enabled {
                    tf!(
                        "Pasta compartilhada como “{}”.",
                        "Folder shared as “{}”.",
                        self.name.trim()
                    )
                } else {
                    t!("Compartilhamento removido.", "Share removed.").into()
                });
                self.reload(ctx, false);
            }
            Task::Permissions(issues) => {
                self.issues = issues;
                self.error = None;
                self.notice = Some(t!("Permissões corrigidas.", "Permissions fixed.").into());
            }
            Task::Password(Ok(())) => {
                self.dialog = Dialog::None;
                self.error = None;
                self.notice = Some(t!("Senha do Samba definida.", "Samba password set.").into());
            }
            Task::Password(Err(e)) => {
                if let Dialog::Password { error, .. } = &mut self.dialog {
                    *error = Some(e);
                } else {
                    self.error = Some(e);
                }
            }
            Task::Setup {
                remaining,
                apply_after,
            } => {
                self.setup = remaining;
                if !self.setup.is_empty() {
                    self.error = Some(tf!(
                        "O preparo terminou, mas ainda falta: {}.",
                        "The setup finished, but this is still needed: {}.",
                        self.setup.join("; ")
                    ));
                } else if apply_after {
                    self.apply(ctx);
                } else {
                    self.reload(ctx, false);
                    self.notice = Some(
                        t!(
                            "Este computador está pronto para compartilhar pastas.",
                            "This computer is ready to share folders."
                        )
                        .into(),
                    );
                }
            }
            Task::Status(rows) => {
                self.dialog = Dialog::Status {
                    rows,
                    connections: None,
                }
            }
            Task::Addresses(addresses) => self.dialog = Dialog::Addresses(addresses),
            Task::Connections(r) => {
                if let Dialog::Status { connections, .. } = &mut self.dialog {
                    *connections = Some(r);
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.busy.is_some();

        if let Some(e) = &self.error
            && fluent::info_bar(
                ui,
                fluent::Severity::Error,
                t!("Não foi possível concluir", "Could not complete"),
                e,
                true,
            )
        {
            self.error = None;
        }
        if let Some(n) = &self.notice
            && fluent::info_bar(ui, fluent::Severity::Success, t!("Pronto", "Done"), n, true)
        {
            self.notice = None;
        }
        fluent::enabled_if(ui, !busy, |ui| self.fields(ui, &ctx));
        if let Some((_, label)) = &self.busy {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                fluent::progress_ring(ui, None, 16.0);
                ui.label(fluent::caption(*label));
            });
        }
        self.dialogs(ui.ctx());
    }

    fn fields(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = fluent::pal();
        if !self.setup.is_empty() {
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
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if fluent::button(
                        ui,
                        fluent::BtnKind::Standard,
                        Some(I::KEY),
                        t!("Preparar agora (root)", "Prepare now (root)"),
                    )
                    .clicked()
                    {
                        self.start_setup(ctx, false);
                    }
                });
            });
            ui.add_space(fluent::SP_S);
        }
        if self.enabled && !self.issues.is_empty() {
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
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let needs_root = self.issues.iter().any(|i| !i.owned_by_me);
                    let label = if needs_root {
                        t!("Corrigir permissões (root)", "Fix permissions (root)")
                    } else {
                        t!("Corrigir permissões", "Fix permissions")
                    };
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::KEY), label).clicked()
                    {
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
                });
            });
            ui.add_space(8.0);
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
            fluent::card(ui, |ui| {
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
                    ui.label(RichText::new(e).size(12.0).color(p.critical));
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
                let me = &self.me;
                let mut open_pw = false;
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
                                ui.label(fluent::icon_text(icon, 16.0).color(p.text_secondary));
                                ui.add(egui::Label::new(fluent::body(shown)).truncate());
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            fluent::combo_box(
                                ui,
                                &format!("share-acc-{i}"),
                                &mut row.selected,
                                &access_labels(),
                                ACCESS_W,
                            );
                            if who == me
                                && fluent::button(
                                    ui,
                                    fluent::BtnKind::Standard,
                                    Some(I::LOCK),
                                    t!("Alterar senha…", "Change password…"),
                                )
                                .clicked()
                            {
                                open_pw = true;
                            }
                        });
                    });
                }
                if open_pw {
                    self.dialog = Dialog::Password {
                        user: me.clone(),
                        pw: String::new(),
                        confirm: String::new(),
                        error: None,
                    };
                }
            });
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

    fn dialogs(&mut self, ctx: &egui::Context) {
        let p = fluent::pal();
        let busy = self.busy.is_some();
        let mut close = false;
        let mut start_pw: Option<(String, String)> = None;
        let mut start_conn = false;
        match &mut self.dialog {
            Dialog::None => {}
            Dialog::Addresses(addrs) => {
                let r = fluent::content_dialog(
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
                        for (label, addr) in addrs.iter() {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [110.0, 20.0],
                                    egui::Label::new(fluent::caption(label)),
                                );
                                ui.add(egui::Label::new(fluent::body(addr)).truncate());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if fluent::icon_button(ui, I::COPY, t!("Copiar", "Copy"))
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(addr.clone());
                                    }
                                });
                            });
                        }
                    },
                );
                close = r.is_some();
            }
            Dialog::Password {
                user,
                pw,
                confirm,
                error,
            } => {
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
                            egui::TextEdit::singleline(pw)
                                .password(true)
                                .desired_width(w),
                        );
                        ui.add_space(6.0);
                        ui.label(fluent::body(t!("Confirmar senha", "Confirm password")));
                        let r = fluent::text_field(
                            ui,
                            egui::TextEdit::singleline(confirm)
                                .password(true)
                                .desired_width(w),
                        );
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
                                ui.label(fluent::caption(t!(
                                    "Aguardando a autenticação de administrador…",
                                    "Waiting for administrator authentication…"
                                )));
                            });
                        }
                    },
                );
                match r {
                    Some(fluent::DialogResult::Primary) => submit = true,
                    Some(_) => close = true,
                    None => {}
                }
                if submit && !busy {
                    if pw.is_empty() {
                        *error = Some(t!("Informe a senha.", "Enter the password.").into());
                    } else if pw != confirm {
                        *error = Some(
                            t!("As senhas não conferem.", "The passwords do not match.").into(),
                        );
                    } else {
                        *error = None;
                        start_pw = Some((user.clone(), pw.clone()));
                    }
                }
            }
            Dialog::Status { rows, connections } => {
                let r = fluent::content_dialog(
                    ctx,
                    t!("Status do Samba", "Samba status"),
                    Some(t!("Ver conexões (root)", "View connections (root)")),
                    None,
                    t!("Fechar", "Close"),
                    fluent::DialogResult::Close,
                    |ui| {
                        for (label, value, ok) in rows.iter() {
                            ui.horizontal_top(|ui| {
                                let (icon, col) = if *ok {
                                    (I::CHECK_CIRCLE, p.success)
                                } else {
                                    (I::WARNING, p.caution)
                                };
                                ui.label(fluent::icon_text(icon, 16.0).color(col));
                                ui.add_sized(
                                    [210.0, 20.0],
                                    egui::Label::new(fluent::caption(label)),
                                );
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
                                ui.horizontal(|ui| {
                                    fluent::progress_ring(ui, None, 16.0);
                                    ui.label(fluent::caption(t!(
                                        "Aguardando a autenticação de administrador…",
                                        "Waiting for administrator authentication…"
                                    )));
                                });
                            }
                            None => {}
                        }
                    },
                );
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
            self.start(
                ctx,
                t!("Definindo a senha do Samba…", "Setting the Samba password…"),
                move || Ok(Task::Password(samba::set_samba_password(&user, &pw))),
            );
        }
        if start_conn {
            self.start(
                ctx,
                t!("Lendo conexões…", "Reading connections…"),
                || Ok(Task::Connections(samba::samba_connections())),
            );
        }
    }
}

/// Nome sugerido: o nome da pasta sem caracteres que o Samba não aceita.
fn default_name(path: &Path) -> String {
    let base = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| t!("Compartilhamento", "Share").into());
    let clean: String = base
        .chars()
        .filter(|c| !"%<>*?|/\\+=;:\",".contains(*c) && !c.is_control())
        .take(80)
        .collect();
    if clean.trim().is_empty() {
        t!("Compartilhamento", "Share").into()
    } else {
        clean.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compara_permissoes_sem_depender_da_ordem() {
        let mut form = ShareForm::default();
        form.set_snapshot(Snapshot {
            share: Ok(Some(UserShare {
                name: "teste".into(),
                path: "teste".into(),
                comment: String::new(),
                guest_ok: false,
                acl: vec![
                    ("Pessoa".into(), ShareAccess::Full),
                    ("Everyone".into(), ShareAccess::Read),
                ],
            })),
            me: "pessoa".into(),
            users: vec!["pessoa".into(), "terceiro".into()],
            issues: vec![],
            setup: vec![],
        });
        assert!(!form.dirty());
        form.rows[1].selected = access_index(ShareAccess::Deny);
        assert!(form.dirty());
        form.rows[1].selected = access_index(ShareAccess::None);
        assert!(form.dirty());
        form.rows[1].selected = access_index(ShareAccess::Full);
        assert!(!form.dirty());
        form.rows[2].selected = access_index(ShareAccess::Deny);
        assert!(form.dirty());
        assert_eq!(form.wanted().acl.len(), 3);
    }
}
