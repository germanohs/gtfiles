//! Página de backup. O Explorador continua utilizável durante o envio.
mod setup;

use super::app::{GtApp, ToastKind};
use super::desktop::{DialogPurpose, NativeDialogs};
use super::pages::Page;
use crate::app::drive::{
    self, Entry, Frequency, Job, Kind, Login, Outcome, Progress, Remote, Schedule, Space, Stats,
};
use crate::core::{
    models::{fmt_eta, fmt_rate, folder_display_name, format_size},
    operation_progress::CancelToken,
};
use crate::fluent::*;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{io, thread};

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
    frequency: usize,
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

// O eframe deste projeto não abre links. Só chamamos o navegador com endereços
// fixos ou com a URL de login local validada pelo módulo de integração.
pub(super) fn open_in_browser(url: &str) {
    #[cfg(windows)]
    let _ = crate::platform::desktop::open_with_default_app(Path::new(url));
    #[cfg(unix)]
    {
        let opener = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let url = url.to_owned();
        thread::spawn(move || {
            let _ = std::process::Command::new(opener).arg(url).status();
        });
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
            Ok(Outcome::MissingTool) => {
                self.set_accounts(Vec::new(), None);
                self.missing_tool = true;
            }
            Ok(Outcome::Remotes(list)) => self.set_accounts(list, None),
            Ok(Outcome::Connected(list, space)) => {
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
            Ok(Outcome::Entries(path, items)) => self.browser = Some((path, items)),
            Ok(Outcome::Space(space)) => self.space = Some(space),
            Ok(Outcome::Done(text)) => {
                self.space = None;
                self.notice = Some((false, text.clone()));
                return Some((text, ToastKind::Success));
            }
            Err(_) if task.switched_login && task.cancel.is_cancelled() => return None,
            Err(_) if task.cancel.is_cancelled() => {
                return Some((
                    t!("Operação cancelada.", "Operation canceled.").into(),
                    ToastKind::Info,
                ));
            }
            Err(e) => {
                let text = e.to_string();
                self.notice = Some((true, text.clone()));
                return Some((text, ToastKind::Error));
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

    fn status_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(task) = &mut self.task {
            card(ui, |ui| {
                ui.label(body_strong(&task.stage));
                if let Some(prompt) = task.login_prompt {
                    ui.label(body(prompt));
                }
                let stats = &task.stats;
                let fraction =
                    (stats.total_bytes > 0).then(|| stats.bytes as f32 / stats.total_bytes as f32);
                progress_bar(ui, fraction, ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if let Some(url) = &task.login_url
                        && button(
                            ui,
                            BtnKind::Standard,
                            Some(icon::GLOBE),
                            t!("Reabrir navegador", "Reopen browser"),
                        )
                        .clicked()
                    {
                        open_in_browser(url);
                    }
                    if stats.total_bytes > 0 {
                        ui.label(caption(format!(
                            "{} / {}  ·  {}  ·  ETA {}",
                            format_size(stats.bytes),
                            format_size(stats.total_bytes),
                            fmt_rate(stats.speed),
                            fmt_eta(stats.total_bytes.saturating_sub(stats.bytes), stats.speed)
                        )));
                    }
                    if button(
                        ui,
                        BtnKind::Standard,
                        Some(icon::X),
                        t!("Cancelar", "Cancel"),
                    )
                    .clicked()
                    {
                        task.cancel.cancel();
                    }
                });
                // O Google pode exibir o erro apenas no navegador. Não dependa
                // do retorno do OAuth para a pessoa poder sair dessa tela.
                if task.login_prompt.is_some() {
                    ui.add_space(SP_S);
                    ui.label(body_strong(t!(
                        "Apareceu o erro 403 de limite de login?",
                        "Did you see a 403 sign-in rate limit error?"
                    )));
                    ui.label(caption(t!(
                        "Escolha outra opção para encerrar esta tentativa. Sua seleção será mantida.",
                        "Choose another option to end this attempt and keep your selection."
                    )));
                    ui.horizontal_wrapped(|ui| {
                        let web = button(
                            ui,
                            BtnKind::Standard,
                            Some(icon::GLOBE),
                            t!("Abrir o Drive", "Open Drive"),
                        )
                        .clicked();
                        let setup = button(
                            ui,
                            BtnKind::Standard,
                            Some(icon::USER),
                            t!("Configurar conexão própria", "Set up your own connection"),
                        )
                        .clicked();
                        if web || setup {
                            task.switched_login = true;
                            task.cancel.cancel();
                            self.setup = setup;
                            if web {
                                open_in_browser(DRIVE_WEB);
                            }
                        }
                    });
                }
            });
            ui.add_space(SP_S);
        } else if let Some((error, text)) = &self.notice {
            let severity = if *error {
                Severity::Error
            } else {
                Severity::Success
            };
            if info_bar(ui, severity, "", text, true) {
                self.notice = None;
            }
            ui.add_space(SP_S);
        }
    }

    fn account_ui(&mut self, ui: &mut egui::Ui) {
        let Some(current) = self.remotes.get(self.index).cloned() else {
            return;
        };
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(body_strong(t!("Destino", "Destination")));
                if self.remotes.len() > 1 {
                    let names: Vec<_> = self.remotes.iter().map(label).collect();
                    if combo_box(ui, "drive-account", &mut self.index, &names, 240.0) {
                        self.space = None;
                        self.forget = false;
                        self.browser = None;
                        self.notice = None;
                    }
                } else {
                    ui.label(body(label(&current)));
                }
                if let Some(space) = &self.space {
                    let size = |s: Option<u64>| s.map(format_size).unwrap_or_else(|| "—".into());
                    ui.label(caption(tf!(
                        "Livre: {}  ·  Total: {}",
                        "Free: {}  ·  Total: {}",
                        size(space.free),
                        size(space.total)
                    )));
                } else if button(
                    ui,
                    BtnKind::Subtle,
                    Some(icon::HARD_DRIVES),
                    t!("Ver espaço livre", "Check free space"),
                )
                .clicked()
                {
                    self.start(Job::Space(current.clone()));
                }
                if current.kind == Kind::Managed
                    && button(ui, BtnKind::Subtle, None, t!("Desconectar…", "Disconnect…"))
                        .clicked()
                {
                    self.forget = !self.forget;
                }
            });
            if self.forget && current.kind == Kind::Managed {
                ui.label(body(t!("Remover as credenciais locais? Seus backups permanecem no Drive. Para revogar o acesso, use sua Conta Google.","Remove local credentials? Backups stay on Drive. Revoke access in your Google Account.")));
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        BtnKind::Standard,
                        None,
                        t!("Remover conexão", "Remove connection"),
                    )
                    .clicked()
                    {
                        self.start(Job::Forget);
                    }
                    if button(ui, BtnKind::Subtle, None, t!("Cancelar", "Cancel")).clicked() {
                        self.forget = false;
                    }
                });
            }
            if current.kind == Kind::Crypt {
                ui.label(caption(t!("Confira se o destino criptografado aponta para o Google Drive. Guarde a chave fora do backup.","Check that your encrypted destination points to Google Drive. Store the key outside your backup.")));
            }
            ui.horizontal_wrapped(|ui| {
                if !self.remotes.iter().any(|r| r.kind == Kind::Managed)
                    && button(
                        ui,
                        BtnKind::Standard,
                        Some(icon::USER),
                        t!("Configurar conexão própria", "Set up your own connection"),
                    )
                    .clicked()
                {
                    self.setup = true;
                }
                help_link(
                    ui,
                    t!("Abrir o Drive no navegador", "Open Drive in browser"),
                    DRIVE_WEB,
                );
            });
        });
    }

    fn sources_ui(
        &mut self,
        ui: &mut egui::Ui,
        dialogs: &NativeDialogs,
        current: &Path,
        remote: &Remote,
    ) {
        card(ui, |ui| {
            ui.label(body_strong(t!(
                "O que você quer salvar?",
                "What would you like to back up?"
            )));
            ui.label(caption(t!("As cópias ficam em GTFiles/Atual. Se você apagar um arquivo no computador, a cópia continua no Drive.","Copies go to GTFiles/Atual. Deleting a file on your computer keeps its copy on Drive.")));
            ui.horizontal_wrapped(|ui| {
                if button(
                    ui,
                    if self.sources.is_empty() {
                        BtnKind::Accent
                    } else {
                        BtnKind::Standard
                    },
                    Some(icon::FOLDER),
                    t!("Escolher pasta", "Choose folder"),
                )
                .clicked()
                {
                    dialogs.pick_folder(
                        ui.ctx(),
                        t!("Adicionar ao backup", "Add to backup"),
                        current,
                        DialogPurpose::DriveSource,
                    );
                }
                if button(
                    ui,
                    BtnKind::Subtle,
                    None,
                    t!("Usar pasta atual", "Use current folder"),
                )
                .clicked()
                {
                    self.add_sources(vec![current.to_owned()]);
                }
                if !self.sources.is_empty()
                    && button(
                        ui,
                        BtnKind::Subtle,
                        None,
                        t!("Limpar seleção", "Clear selection"),
                    )
                    .clicked()
                {
                    self.sources.clear();
                    self.notice = None;
                }
            });
            if self.sources.is_empty() {
                ui.label(caption(t!(
                    "Você também pode arrastar arquivos e pastas para esta janela.",
                    "You can also drag files and folders into this window."
                )));
            } else {
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .id_salt("backup-files")
                    .max_height(136.0)
                    .show_rows(ui, 32.0, self.sources.len(), |ui, rows| {
                        for i in rows {
                            ui.horizontal(|ui| {
                                if icon_button(
                                    ui,
                                    icon::X,
                                    t!("Remover da lista", "Remove from list"),
                                )
                                .clicked()
                                {
                                    remove = Some(i);
                                }
                                let path = &self.sources[i];
                                let full = path.to_string_lossy();
                                ui.add(
                                    egui::Label::new(body(folder_display_name(path))).truncate(),
                                )
                                .on_hover_text(full.as_ref());
                                if let Some(parent) = path.parent()
                                    && ui.available_width() > 48.0
                                {
                                    ui.add(
                                        egui::Label::new(caption(parent.to_string_lossy()))
                                            .truncate(),
                                    )
                                    .on_hover_text(full.as_ref());
                                }
                            });
                        }
                    });
                if let Some(i) = remove {
                    self.sources.remove(i);
                    self.notice = None;
                }
            }
            ui.add_space(SP_S);
            ui.horizontal_wrapped(|ui| {
                if !self.sources.is_empty() {
                    for (preview, kind, text) in [
                        (false, BtnKind::Accent, t!("Fazer backup", "Back up now")),
                        (true, BtnKind::Standard, t!("Simular", "Preview")),
                    ] {
                        if button(ui, kind, None, text).clicked() {
                            self.start(Job::Backup {
                                remote: remote.clone(),
                                sources: self.sources.clone(),
                                preview,
                            });
                        }
                    }
                }
                if button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::DOWNLOAD_SIMPLE),
                    t!("Histórico e restauração", "History and restore"),
                )
                .clicked()
                {
                    self.start(Job::Browse(remote.clone(), String::new()));
                }
            });
        });
    }

    fn schedule_ui(&mut self, ui: &mut egui::Ui, remote: Option<&Remote>) {
        let labels = [
            t!("Diário", "Daily"),
            t!("Semanal", "Weekly"),
            t!("Mensal", "Monthly"),
        ];
        let frequencies = [Frequency::Daily, Frequency::Weekly, Frequency::Monthly];
        expander(
            ui,
            "drive-schedule",
            t!("Backup agendado", "Scheduled backup"),
            self.schedule.is_some(),
            |ui| {
                ui.label(caption(t!("Um plano por usuário. Executa com o GT Files aberto ou na próxima abertura, se estiver atrasado.","One plan per user. Runs while GT Files is open or at the next launch if overdue.")));
                if let Some(plan) = &self.schedule {
                    let frequency = labels[frequencies
                        .iter()
                        .position(|f| *f == plan.frequency)
                        .unwrap()];
                    ui.label(body(tf!(
                        "{frequency} · {} · Próximo: {}",
                        "{frequency} · {} · Next: {}",
                        label(&plan.remote),
                        plan.next_run()
                    )));
                    ui.collapsing(
                        tf!("{} origem(ns)", "{} source(s)", plan.sources.len()),
                        |ui| {
                            for path in &plan.sources {
                                ui.label(caption(path.display().to_string()));
                            }
                        },
                    );
                    if button(
                        ui,
                        BtnKind::Standard,
                        None,
                        t!("Desativar agendamento", "Disable schedule"),
                    )
                    .clicked()
                    {
                        match plan.remove() {
                            Ok(()) => self.schedule = None,
                            Err(e) => self.notice = Some((true, e.to_string())),
                        }
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        combo_box(ui, "frequency", &mut self.frequency, &labels, 142.0);
                        if enabled_if(ui, remote.is_some() && !self.sources.is_empty(), |ui| {
                            button(
                                ui,
                                BtnKind::Standard,
                                Some(icon::CLOCK),
                                t!("Agendar seleção", "Schedule selection"),
                            )
                        })
                        .clicked()
                            && let Some(r) = remote
                        {
                            match Schedule::create(
                                r.clone(),
                                self.sources.clone(),
                                frequencies[self.frequency],
                            ) {
                                Ok(plan) => self.schedule = Some(plan),
                                Err(e) => self.notice = Some((true, e.to_string())),
                            }
                        }
                    });
                }
            },
        );
    }

    fn restore_ui(
        &mut self,
        ui: &mut egui::Ui,
        dialogs: &NativeDialogs,
        current: &Path,
        remote: &Remote,
    ) {
        let Some((path, entries)) = &self.browser else {
            return;
        };
        let mut browse = None;
        let mut close = false;
        let ctx = ui.ctx().clone();
        let restore = |item: String| {
            dialogs.pick_folder(
                &ctx,
                t!("Restaurar em nova subpasta", "Restore in a new subfolder"),
                current,
                DialogPurpose::DriveRestore(remote.clone(), item),
            )
        };
        card(ui, |ui| {
            ui.label(body_strong(format!("GTFiles/{path}")));
            ui.label(caption(t!("Atual contém as cópias mais recentes. Cada data do histórico contém só os itens substituídos. A restauração cria uma subpasta nova.","Atual contains the latest copies. Each history date holds only replaced items. Restoring creates a new subfolder.")));
            ui.horizontal_wrapped(|ui| {
                close = button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::ARROW_LEFT),
                    t!("Voltar ao backup", "Back to backup"),
                )
                .clicked();
                if !path.is_empty() {
                    if button(
                        ui,
                        BtnKind::Standard,
                        Some(icon::ARROW_UP),
                        t!("Subir", "Up"),
                    )
                    .clicked()
                    {
                        browse = Some(path.rsplit_once('/').map_or("", |p| p.0).to_string());
                    }
                    if button(
                        ui,
                        BtnKind::Accent,
                        Some(icon::DOWNLOAD_SIMPLE),
                        t!("Restaurar pasta", "Restore folder"),
                    )
                    .clicked()
                    {
                        restore(path.clone());
                    }
                }
            });
            if entries.is_empty() {
                ui.label(caption(t!(
                    "Nenhum item nesta pasta.",
                    "No items in this folder."
                )));
            }
            egui::ScrollArea::vertical()
                .id_salt(("restore", path))
                .max_height(330.0)
                .show_rows(ui, 40.0, entries.len(), |ui, rows| {
                    for i in rows {
                        let entry = &entries[i];
                        let icon = if entry.is_dir {
                            icon::FOLDER
                        } else {
                            icon::DOWNLOAD_SIMPLE
                        };
                        if list_item(ui, false, Some(icon), &entry.name).clicked() {
                            let item = if path.is_empty() {
                                entry.name.clone()
                            } else {
                                format!("{path}/{}", entry.name)
                            };
                            if entry.is_dir {
                                browse = Some(item);
                            } else {
                                restore(item);
                            }
                        }
                    }
                });
        });
        if close {
            self.browser = None;
        }
        if let Some(path) = browse {
            self.start(Job::Browse(remote.clone(), path));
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
