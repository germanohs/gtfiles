//! Aba "Compartilhar" das Propriedades de pasta: compartilhamento Samba (usershare) na rede
//! local, com as mesmas funções da aba Compartilhar do Dolphin.
mod dialogs;
mod fields;

use eframe::egui;
use std::path::{Path, PathBuf};

use self::dialogs::Dialog;
use super::background::Request;
use crate::fluent;
use crate::platform::samba::{self, PermissionIssue, ShareAccess, UserShare};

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

struct AccessRow {
    user: String,
    initial: ShareAccess,
    selected: ShareAccess,
}

impl AccessRow {
    fn new(user: String, access: ShareAccess) -> Self {
        Self {
            user,
            initial: access,
            selected: access,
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
                            r.initial = *acc;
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
                        r.selected = ShareAccess::Read;
                    } else if r.user == self.me {
                        r.selected = ShareAccess::Full;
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
                .filter(|row| row.selected != ShareAccess::None)
                .map(|row| (row.user.clone(), row.selected))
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
                if let Dialog::Password(form) = &mut self.dialog {
                    form.error = Some(e);
                } else {
                    self.error = Some(e);
                }
            }
            Task::Setup {
                remaining,
                apply_after,
            } => {
                self.setup = remaining;
                self.setup_finished(ctx, apply_after);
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

    fn setup_finished(&mut self, ctx: &egui::Context, apply_after: bool) {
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
            busy_row(ui, label);
        }
        self.dialogs(ui.ctx());
    }
}

/// Anel de andamento com o que está sendo feito.
fn busy_row(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        fluent::progress_ring(ui, None, 16.0);
        ui.label(fluent::caption(label));
    });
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
        form.rows[1].selected = ShareAccess::Deny;
        assert!(form.dirty());
        form.rows[1].selected = ShareAccess::None;
        assert!(form.dirty());
        form.rows[1].selected = ShareAccess::Full;
        assert!(!form.dirty());
        form.rows[2].selected = ShareAccess::Deny;
        assert!(form.dirty());
        assert_eq!(form.wanted().acl.len(), 3);
    }
}
