//! Aba "Compartilhar" das Propriedades de pasta: compartilhamento Samba (usershare) na rede
//! local, com as mesmas funções da aba Compartilhar do Dolphin.
mod dialogs;
mod fields;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use kit_rune::prelude::*;
use kit_rune::rune::Waker;
use kit_rune::rune_kit::Callout;

use self::dialogs::Sheet;
use super::app::GtApp;
use super::background::Request;
use super::controls::tool;
use super::properties::waiting;
use crate::platform::samba::{self, PermissionIssue, ShareAccess, UserShare};

/// Nome do Samba para "qualquer pessoa".
const EVERYONE: &str = "Everyone";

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
    Loaded(Box<Snapshot>),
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
pub(super) struct ShareForm {
    path: PathBuf,
    original: Option<UserShare>,
    enabled: bool,
    name: TextEdit,
    guest_ok: bool,
    /// Vazia enquanto a primeira leitura não termina.
    rows: Vec<AccessRow>,
    /// Linha de `rows` com a lista de acessos aberta.
    picking: Option<usize>,
    me: String,
    issues: Vec<PermissionIssue>,
    /// O que falta neste computador para compartilhar (Samba, grupo, serviço); vazio = pronto.
    setup: Vec<String>,
    error: Option<String>,
    notice: Option<String>,
    busy: Option<(Request<Task>, &'static str)>,
    sheet: Sheet,
}

impl ShareForm {
    pub(super) fn load(waker: &Waker, path: &Path) -> Self {
        let mut form = Self {
            path: path.to_path_buf(),
            ..Default::default()
        };
        form.reload(waker);
        form
    }

    /// Um diálogo ou uma lista da aba está por cima das janelas.
    pub(super) fn covers(&self) -> bool {
        self.picking.is_some() || !matches!(self.sheet, Sheet::None)
    }

    fn reload(&mut self, waker: &Waker) {
        let path = self.path.clone();
        self.start(
            waker,
            t!("Lendo compartilhamento…", "Reading share…"),
            move || Ok(Task::Loaded(Box::new(Snapshot::read(&path)))),
        );
    }

    fn set_snapshot(&mut self, snapshot: Snapshot) {
        let (share, error) = match snapshot.share {
            Ok(share) => (share, None),
            Err(error) => (None, Some(error)),
        };
        self.setup = snapshot.setup;
        // Enquanto o computador não está preparado, o aviso de preparo já explica a falha.
        self.error = error.filter(|_| self.setup.is_empty());
        self.me = snapshot.me;
        let mut users = snapshot.users;
        if !self.me.is_empty() && !users.contains(&self.me) {
            users.push(self.me.clone());
        }
        let mut rows: Vec<_> = std::iter::once(EVERYONE.to_owned())
            .chain(users)
            .map(|user| AccessRow::new(user, ShareAccess::None))
            .collect();
        match &share {
            Some(share) => {
                self.enabled = true;
                self.name = TextEdit::new(&share.name);
                self.guest_ok = share.guest_ok;
                for (who, access) in &share.acl {
                    match rows.iter_mut().find(|r| r.user.eq_ignore_ascii_case(who)) {
                        Some(row) => {
                            row.initial = *access;
                            row.selected = *access;
                        }
                        None => rows.push(AccessRow::new(who.clone(), *access)),
                    }
                }
            }
            None => {
                // Padrão do Dolphin: todos leem, o dono tem controle total.
                self.enabled = false;
                self.name = TextEdit::new(default_name(&self.path));
                self.guest_ok = false;
                for row in &mut rows {
                    if row.user == EVERYONE {
                        row.selected = ShareAccess::Read;
                    } else if row.user == self.me {
                        row.selected = ShareAccess::Full;
                    }
                }
            }
        }
        self.rows = rows;
        self.picking = None;
        self.original = share;
        self.issues = snapshot.issues;
    }

    fn share_name(&self) -> &str {
        self.name.text.trim()
    }

    fn wanted(&self) -> UserShare {
        let original = self.original.as_ref();
        UserShare {
            name: self.share_name().to_owned(),
            path: original.map_or_else(|| self.path.clone(), |o| o.path.clone()),
            comment: original.map(|o| o.comment.clone()).unwrap_or_default(),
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
                original.name != self.share_name()
                    || original.guest_ok != self.guest_ok
                    || self.rows.iter().any(|row| row.selected != row.initial)
            }
        }
    }

    fn start_setup(&mut self, waker: &Waker, apply_after: bool) {
        self.error = None;
        self.start(
            waker,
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

    fn apply(&mut self, waker: &Waker) {
        if !self.setup.is_empty() {
            self.start_setup(waker, true);
            return;
        }
        let wanted = self.enabled.then(|| self.wanted());
        let previous = self.original.as_ref().map(|o| o.name.clone());
        self.notice = None;
        self.start(
            waker,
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
        waker: &Waker,
        label: &'static str,
        job: impl FnOnce() -> Result<Task, String> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        // Os testes nunca chegam ao Samba nem ao pkexec de verdade: eles mesmos dão a resposta.
        let request = if cfg!(test) {
            Request::Idle
        } else {
            Request::start(waker, job)
        };
        self.busy = Some((request, label));
    }

    /// Devolve `true` quando a tarefa em andamento terminou.
    pub(super) fn poll(&mut self, waker: &Waker) -> bool {
        let Some((request, _)) = &mut self.busy else {
            return false;
        };
        let Some(result) = request.take_result() else {
            return false;
        };
        self.busy = None;
        match result {
            Ok(task) => self.finish(task, waker),
            Err(message) => self.error = Some(message),
        }
        true
    }

    fn finish(&mut self, task: Task, waker: &Waker) {
        match task {
            Task::Loaded(snapshot) => self.set_snapshot(*snapshot),
            Task::Applied => {
                self.notice = Some(if self.enabled {
                    tf!(
                        "Pasta compartilhada como “{}”.",
                        "Folder shared as “{}”.",
                        self.share_name()
                    )
                } else {
                    t!("Compartilhamento removido.", "Share removed.").into()
                });
                self.reload(waker);
            }
            Task::Permissions(issues) => {
                self.issues = issues;
                self.error = None;
                self.notice = Some(t!("Permissões corrigidas.", "Permissions fixed.").into());
            }
            Task::Password(result) => self.password_answered(result),
            Task::Setup {
                remaining,
                apply_after,
            } => {
                self.setup = remaining;
                self.setup_finished(waker, apply_after);
            }
            Task::Status(rows) => {
                self.sheet = Sheet::Status {
                    rows,
                    connections: None,
                };
            }
            Task::Addresses(addresses) => self.sheet = Sheet::Addresses(addresses),
            Task::Connections(result) => {
                if let Sheet::Status { connections, .. } = &mut self.sheet {
                    *connections = Some(result);
                }
            }
        }
    }

    fn setup_finished(&mut self, waker: &Waker, apply_after: bool) {
        if !self.setup.is_empty() {
            self.error = Some(tf!(
                "O preparo terminou, mas ainda falta: {}.",
                "The setup finished, but this is still needed: {}.",
                self.setup.join("; ")
            ));
        } else if apply_after {
            self.apply(waker);
        } else {
            self.reload(waker);
            self.notice = Some(
                t!(
                    "Este computador está pronto para compartilhar pastas.",
                    "This computer is ready to share folders."
                )
                .into(),
            );
        }
    }

    pub(super) fn body(&self, k: &Kit, id: u64, popups: &mut Vec<El>) -> El {
        let error = self.error.as_ref().map(|error| {
            Callout::danger()
                .title(t!("Não foi possível concluir", "Could not complete"))
                .description(error.as_str())
                .wrap_anywhere()
                .role("alert")
                .trailing(clear(k, id, |form| form.error = None))
                .build(k)
                .key("share-error")
        });
        let notice = self.notice.as_ref().map(|notice| {
            Callout::success()
                .title(t!("Pronto", "Done"))
                .description(notice.as_str())
                .wrap_anywhere()
                .role("status")
                .trailing(clear(k, id, |form| form.notice = None))
                .build(k)
                .key("share-notice")
        });
        // Antes da primeira leitura não há o que preencher.
        let content = if self.rows.is_empty() {
            self.progress(k)
        } else {
            Some(self.fields(k, id, popups).key("share-fields"))
        };
        col()
            .w_full()
            .gap(16.0)
            .children(error)
            .children(notice)
            .children(content)
    }

    fn progress(&self, k: &Kit) -> Option<El> {
        let (_, label) = self.busy.as_ref()?;
        Some(waiting(k, label).key("share-busy"))
    }

    /// O pé da janela: o que está sendo feito, desfazer e aplicar.
    pub(super) fn footer(&self, k: &Kit, id: u64) -> Vec<El> {
        let dirty = self.dirty() && self.busy.is_none();
        let valid = !self.enabled || samba::validate_share_name(&self.name.text).is_ok();
        let undo = Button::new(t!("Desfazer", "Undo"))
            .disabled(!dirty)
            .on_press(act(id, |form, waker| form.reload(waker)))
            .build(k)
            .key("share-undo");
        let apply = primary(k, t!("Aplicar", "Apply"))
            .icon(&icon::CHECK)
            .disabled(!dirty || !valid)
            .on_press(act(id, |form, waker| form.apply(waker)))
            .build(k)
            .key("share-apply");
        let progress = self.progress(k).filter(|_| !self.rows.is_empty());
        let progress = progress.map(|shown| shown.grow(1.0).min_w(180.0));
        progress.into_iter().chain([undo, apply]).collect()
    }
}

/// O que um botão faz no formulário da janela `id`.
fn act(id: u64, f: impl Fn(&mut ShareForm, &Waker) + 'static) -> impl Fn(&mut GtApp) + 'static {
    move |s| {
        let waker = s.waker.clone();
        if let Some(form) = s.properties.share_form(id) {
            f(form, &waker);
        }
    }
}

/// O X que tira um aviso da aba.
fn clear(k: &Kit, id: u64, f: fn(&mut ShareForm)) -> El {
    tool(&icon::X, t!("Fechar", "Close"))
        .on_press(act(id, move |form, _| f(form)))
        .build(k)
        .key("share-clear")
}

/// Nome sugerido: o nome da pasta sem caracteres que o Samba não aceita.
fn default_name(path: &Path) -> String {
    let base = path.file_name().map_or_else(
        || t!("Compartilhamento", "Share").into(),
        |name| name.to_string_lossy().into_owned(),
    );
    let clean: String = base
        .chars()
        .filter(|c| !"%<>*?|/\\+=;:\",".contains(*c) && !c.is_control())
        .take(80)
        .collect();
    if clean.trim().is_empty() {
        t!("Compartilhamento", "Share").into()
    } else {
        clean.trim().to_owned()
    }
}
