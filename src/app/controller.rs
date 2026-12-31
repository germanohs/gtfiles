//! Canal de eventos e inicialização do controlador da interface.
mod archive;
#[cfg(feature = "gui")]
mod entry;
mod events;
mod export;
mod listing;
mod navigation;
mod operations;
mod sidebar;

use std::sync::{Arc, RwLock, mpsc};
use std::thread;

#[cfg(feature = "gui")]
pub(crate) use self::entry::EntryEdit;
pub use self::events::EventOutcome;
use self::navigation::PendingNavigation;
use crate::app::history::{History, Kind, Ticket};
use crate::app::settings_store::{SettingsWriter, save_with_path};
use crate::app::state::{AppState, UiEvent};

type Notifier = Arc<dyn Fn() + Send + Sync>;

/// Canal de eventos que também "acorda" a interface (o `Waker` do Rune)
/// a cada mensagem — a UI fica 100% ociosa (0% CPU) quando nada acontece.
#[derive(Clone)]
pub struct EventSender {
    tx: mpsc::Sender<UiEvent>,
    notifier: Arc<RwLock<Option<Notifier>>>,
}

impl EventSender {
    #[expect(
        clippy::result_large_err,
        reason = "Preserva o tipo de erro público do canal de eventos"
    )]
    pub fn send(&self, ev: UiEvent) -> Result<(), mpsc::SendError<UiEvent>> {
        self.tx.send(ev)?;
        if let Ok(guard) = self.notifier.read()
            && let Some(n) = guard.as_ref()
        {
            n();
        }
        Ok(())
    }

    /// O trabalho pode publicar prévias pelo canal. Ao cancelar, ele pode
    /// omitir o evento final que substituiria uma listagem mais recente.
    fn spawn(
        &self,
        name: &str,
        run: impl FnOnce(EventSender) -> Option<UiEvent> + Send + 'static,
    ) -> std::io::Result<()> {
        let tx = self.clone();
        thread::Builder::new().name(name.into()).spawn(move || {
            if let Some(event) = run(tx.clone()) {
                let _ = tx.send(event);
            }
        })?;
        Ok(())
    }
}

/// UI-agnostic application controller.
/// Drives navigation, directory loading, search, copy/delete/root operations,
/// 7-Zip archives, storage volumes, and network shares for any UI frontend.
pub struct ExplorerController {
    pub state: AppState,
    pub history: Option<History>,
    tx: EventSender,
    rx: mpsc::Receiver<UiEvent>,
    cache: super::directory::Cache,
    watch: Option<super::directory::Watch>,
    pending_nav: Option<PendingNavigation>,
    sidebar_refreshing: bool,
    sidebar_pending: bool,
}

impl Default for ExplorerController {
    fn default() -> Self {
        Self::new()
    }
}

impl ExplorerController {
    pub fn new() -> Self {
        Self::from_state(AppState::new())
    }

    pub(crate) fn from_state(state: AppState) -> Self {
        let (tx, rx) = mpsc::channel();
        let tx = EventSender {
            tx,
            notifier: Arc::new(RwLock::new(None)),
        };
        let mut ctrl = Self {
            state,
            history: None,
            tx,
            rx,
            pending_nav: None,
            sidebar_refreshing: false,
            sidebar_pending: false,
            cache: Default::default(),
            watch: None,
        };
        ctrl.reload();
        ctrl.refresh_sidebar_data();
        ctrl
    }

    /// Somente a janela ou um cliente explícito opta pela persistência.
    pub fn start_history(
        &mut self,
        path: impl Into<super::history::Location>,
    ) -> std::io::Result<()> {
        let notifier = self.tx.notifier.clone();
        self.history = Some(History::start(path, move || {
            if let Ok(guard) = notifier.read()
                && let Some(n) = guard.as_ref()
            {
                n();
            }
        })?);
        Ok(())
    }

    pub(crate) fn history_ticket(&self, kind: Kind) -> Option<Ticket> {
        if !self.state.settings.record_history {
            return None;
        }
        Some(self.history.as_ref()?.ticket(kind))
    }

    /// Registers a callback invoked (from any thread) whenever a background event is queued.
    pub fn set_notifier(&self, f: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut g) = self.tx.notifier.write() {
            *g = Some(Arc::new(f));
        }
    }

    /// Grava as preferências numa thread própria; o resultado volta pelo canal de eventos.
    pub fn start_settings_writer(&mut self) {
        let tx = self.tx.clone();
        self.state.settings_writer = SettingsWriter::spawn(move |mut settings| {
            let _ = tx.send(UiEvent::SettingsSaved(save_with_path(&mut settings)));
        })
        .ok();
    }

    pub fn directory_changed(&mut self) -> bool {
        !self.state.is_loading
            && !self.state.has_running_operations()
            && self.watch.as_mut().is_some_and(|w| w.changed())
    }

    fn background(
        &mut self,
        name: &str,
        run: impl FnOnce(EventSender) -> UiEvent + Send + 'static,
    ) -> bool {
        if let Err(err) = self.tx.spawn(name, move |tx| Some(run(tx))) {
            self.state.status = tf!(
                "Falha ao iniciar a operação: {err}",
                "Failed to start operation: {err}"
            );
            return false;
        }
        true
    }
}
