//! Página de backup. O Explorador continua utilizável durante o envio.
mod account;
mod restore;
mod schedule;
mod setup;
mod sources;
mod status;

use eframe::egui;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::app::{GtApp, ToastKind};
use super::desktop::open_in_browser;
use super::pages::Page;
use crate::app::drive::{
    self, Entry, Frequency, Job, Kind, Login, Outcome, Progress, Remote, Schedule, Space, Stats,
};
use crate::core::operation_progress::CancelToken;
use crate::fluent::*;

struct Task {
    cancel: CancelToken,
    progress: mpsc::Receiver<Progress>,
    handle: thread::JoinHandle<io::Result<Outcome>>,
    stage: String,
    login_url: Option<String>,
    login_prompt: Option<&'static str>,
    switched_login: bool,
    stats: Stats,
}

#[derive(Default)]
pub(super) struct DrivePanel {
    initialized: bool,
    task: Option<Task>,
    remotes: Vec<Remote>,
    index: usize,
    space: Option<Space>,
    missing_tool: bool,
    setup: bool,
    forget: bool,
    client_id: String,
    secret: String,
    sources: Vec<PathBuf>,
    frequency: Frequency,
    schedule: Option<Schedule>,
    last_poll: Option<Instant>,
    notice: Option<(bool, String)>,
    browser: Option<(String, Vec<Entry>)>,
}

impl Drop for DrivePanel {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancel.cancel();
            let _ = task.handle.join();
        }
    }
}

fn help_link(ui: &mut egui::Ui, title: &str, url: &'static str) {
    if ui.link(title).on_hover_text(url).clicked() {
        open_in_browser(url);
    }
}

const DRIVE_WEB: &str = "https://drive.google.com/drive/my-drive";

fn label(remote: &Remote) -> String {
    let name = &remote.name;
    match remote.kind {
        Kind::Managed => t!("Meu Drive", "My Drive").into(),
        Kind::Drive => format!("Google Drive · {name}"),
        Kind::Crypt => tf!("Criptografado · {name}", "Encrypted · {name}"),
    }
}

impl DrivePanel {
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn cancel(&self) {
        if let Some(t) = &self.task {
            t.cancel.cancel();
        }
    }
    pub fn select(&mut self, paths: Vec<PathBuf>) {
        self.sources = paths;
        self.browser = None;
        self.notice = None;
    }

    pub fn add_sources(&mut self, paths: Vec<PathBuf>) {
        let mut seen: std::collections::HashSet<_> = self.sources.iter().collect();
        let added: Vec<_> = paths.iter().filter(|p| seen.insert(p)).cloned().collect();
        self.sources.extend(added);
        self.browser = None;
        self.notice = None;
    }

    pub fn connect_file(&mut self, path: PathBuf) {
        self.start(Job::Connect(Login::DesktopFile(path)));
    }

    pub fn restore(&mut self, remote: Remote, item: String, parent: PathBuf) {
        self.start(Job::Restore {
            remote,
            item,
            parent,
        });
    }

    fn start(&mut self, job: Job) {
        if self.busy() {
            return;
        }
        let login_prompt = match &job {
            Job::Connect(Login::Simple) => Some(t!(
                "Escolha sua conta Google e confira o acesso pedido pelo rclone.",
                "Choose your Google Account and review the access requested by rclone."
            )),
            Job::Connect(_) => Some(t!(
                "Escolha sua conta Google e confira o nome do aplicativo que você criou.",
                "Choose your Google Account and check the name of the app you created."
            )),
            _ => None,
        };
        let stage = match &job {
            Job::Forget => t!("Desconectando…", "Disconnecting…"),
            Job::Discover => t!("Buscando conexões…", "Finding connections…"),
            Job::Connect(_) => t!("Continue no navegador", "Continue in your browser"),
            Job::Space(_) => t!("Consultando espaço…", "Checking storage…"),
            Job::Browse(..) => t!("Listando backups…", "Listing backups…"),
            Job::Restore { .. } => t!("Restaurando…", "Restoring…"),
            Job::Scheduled(_) => t!("Backup agendado…", "Scheduled backup…"),
            Job::Backup { .. } => t!("Preparando…", "Preparing…"),
        };
        self.notice = None;
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let (tx, progress) = mpsc::channel();
        match thread::Builder::new()
            .name("gt-drive".into())
            .spawn(move || {
                drive::execute(job, &token, &|p| {
                    let _ = tx.send(p);
                })
            }) {
            Ok(handle) => {
                self.task = Some(Task {
                    cancel,
                    progress,
                    handle,
                    stage: stage.into(),
                    login_url: None,
                    login_prompt,
                    switched_login: false,
                    stats: Stats::default(),
                })
            }
            Err(e) => self.notice = Some((true, e.to_string())),
        }
    }

    fn poll(&mut self) -> Option<(String, ToastKind)> {
        let task = self.task.as_mut()?;
        for event in task.progress.try_iter() {
            match event {
                Progress::Stage(s) => {
                    task.stage = s;
                    task.login_url = None;
                    task.login_prompt = None;
                    task.stats = Stats::default();
                }
                Progress::Stats(stats) => task.stats = stats,
                Progress::LoginUrl(url) => task.login_url = Some(url),
            }
        }
        if !task.handle.is_finished() {
            return None;
        }
        let task = self.task.take()?;
        // Relê o plano para mostrar a nova data. Não antecipa a próxima conferência: se o agendado
        // nem começou (backup em curso noutra janela), tentaria de novo a cada quadro.
        if self.schedule.as_ref().is_some_and(Schedule::due)
            && let Ok(plan) = Schedule::load()
        {
            self.schedule = plan;
        }
        let result = task.handle.join().unwrap_or_else(|_| {
            Err(io::Error::other(t!(
                "Tarefa interrompida.",
                "Task interrupted."
            )))
        });
        match result {
            Ok(outcome) => self.finished(outcome),
            Err(_) if task.cancel.is_cancelled() => (!task.switched_login).then(|| {
                (
                    t!("Operação cancelada.", "Operation canceled.").into(),
                    ToastKind::Info,
                )
            }),
            Err(e) => {
                let text = e.to_string();
                self.notice = Some((true, text.clone()));
                Some((text, ToastKind::Error))
            }
        }
    }

    /// Guarda o resultado da tarefa e devolve o aviso para quem está em outra página.
    fn finished(&mut self, outcome: Outcome) -> Option<(String, ToastKind)> {
        match outcome {
            Outcome::MissingTool => {
                self.set_accounts(Vec::new(), None);
                self.missing_tool = true;
            }
            Outcome::Remotes(list) => self.set_accounts(list, None),
            Outcome::Connected(list, space) => {
                self.set_accounts(list, Some(space));
                let message = if self.sources.is_empty() {
                    t!(
                        "Conta conectada. Escolha a pasta que deseja salvar.",
                        "Connected. Choose a folder to back up."
                    )
                } else {
                    t!(
                        "Conta conectada. Confira a seleção e clique em Fazer backup.",
                        "Connected. Review the selection and click Back up now."
                    )
                };
                self.notice = Some((false, message.into()));
                return Some((message.into(), ToastKind::Success));
            }
            Outcome::Entries(path, items) => self.browser = Some((path, items)),
            Outcome::Space(space) => self.space = Some(space),
            Outcome::Done(text) => {
                self.space = None;
                self.notice = Some((false, text.clone()));
                return Some((text, ToastKind::Success));
            }
        }
        None
    }

    fn set_accounts(&mut self, list: Vec<Remote>, space: Option<Space>) {
        let previous = self.remotes.get(self.index);
        self.index = list
            .iter()
            .position(|r| {
                if space.is_some() {
                    r.kind == Kind::Managed
                } else {
                    Some(r) == previous
                }
            })
            .unwrap_or_default();
        self.remotes = list;
        self.forget = false;
        self.missing_tool = false;
        self.setup = false;
        self.secret.clear();
        self.client_id.clear();
        self.space = space;
        self.browser = None;
        self.initialized = true;
    }

    fn check_schedule(&mut self) {
        if self.busy()
            || self
                .last_poll
                .is_some_and(|i| i.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.last_poll = Some(Instant::now());
        match Schedule::load() {
            Ok(plan) => {
                self.schedule = plan;
                if let Some(plan) = self.schedule.as_ref().filter(|p| p.due()) {
                    self.start(Job::Scheduled(plan.clone()));
                }
            }
            Err(e) => self.notice = Some((true, e.to_string())),
        }
    }
}

impl GtApp {
    pub(super) fn poll_drive(&mut self, ctx: &egui::Context) {
        if let Some((text, kind)) = self.drive.poll()
            && (self.page != Page::Drive || self.drive.notice.is_none())
        {
            self.toast(text, kind);
        }
        if !self.ctrl.state.close_after_cancel && std::env::var_os("GT_SCREENSHOT").is_none() {
            self.drive.check_schedule();
        }
        if self.drive.busy() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    pub(super) fn drive_page(&mut self, ui: &mut egui::Ui) {
        let drive = &mut self.drive;
        if !drive.initialized && !drive.busy() {
            drive.initialized = true;
            drive.start(Job::Discover);
        }
        let current = &self.ctrl.state.active_tab().current_path;
        page(ui, "Google Drive", |ui| {
            drive.status_ui(ui);
            if drive.busy() {
                return;
            }
            if drive.setup {
                drive.setup_ui(ui, &self.dialogs);
                return;
            }
            let Some(remote) = drive.remotes.get(drive.index).cloned() else {
                drive.welcome_ui(ui);
                if drive.schedule.is_some() {
                    ui.add_space(SP_S);
                    drive.schedule_ui(ui, None);
                }
                return;
            };
            drive.account_ui(ui);
            ui.add_space(SP_S);
            if drive.browser.is_some() {
                drive.restore_ui(ui, &self.dialogs, current, &remote);
            } else {
                drive.sources_ui(ui, &self.dialogs, current, &remote);
                if !drive.sources.is_empty() || drive.schedule.is_some() {
                    ui.add_space(SP_S);
                    drive.schedule_ui(ui, Some(&remote));
                }
                ui.add_space(SP_S);
                drive.advanced_ui(ui);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_drops_never_change_the_backup_selection() {
        let mut panel = DrivePanel::default();
        panel.select(vec!["data".into()]);
        panel.setup = true;
        panel.drop_files(vec!["bad.txt".into()]);
        panel.drop_files(vec!["credentials.json".into(), "other.json".into()]);
        assert!(matches!(panel.notice, Some((true, _))));
        assert_eq!(panel.sources, [PathBuf::from("data")]);
        assert!(!panel.busy());
    }

    #[test]
    fn adding_files_preserves_selection_until_user_requests_backup() {
        let mut panel = DrivePanel::default();
        panel.select(vec!["a".into()]);
        panel.drop_files(vec!["b".into(), "a".into(), "b".into(), "c".into()]);
        assert_eq!(panel.sources, ["a", "b", "c"].map(PathBuf::from));
        assert!(!panel.busy());
        let remote = Remote {
            name: "GTFiles".into(),
            kind: Kind::Managed,
        };
        panel.set_accounts(
            vec![remote],
            Some(Space {
                free: None,
                total: None,
            }),
        );
        assert_eq!(panel.sources, ["a", "b", "c"].map(PathBuf::from));
        assert!(!panel.busy());
    }
}
