//! Estado da interface e a sua criação a partir das preferências e da linha de comando.
mod actions;
mod events;
mod explorer;
mod navigation;
mod session;
mod shortcuts;
mod status_bar;
#[cfg(test)]
pub(super) mod tests;
mod toolbar;
pub(super) use toolbar::Action as ToolbarAction;

use std::cell::Cell;
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kit_rune::prelude::*;
use kit_rune::rune::{WakeKey, Waker};

use super::background::Request;
use super::desktop::NativeDialogs;
use super::icons;
use super::menus::ContextMenu;
use super::modals::Modal;
use super::network_dialog::NetworkForm;
use super::pages::Page;
use crate::app::controller::ExplorerController;
pub use crate::app::state::Transfer;
use crate::app::state::{AppState, TransferConflict};
use crate::core::parallel::{available_threads, recommended_io_threads};
use crate::core::paths::normalize_lexical;
use crate::core::settings::{ExplorerSettings, Language as Saved, ThemeMode};

/// De quanto em quanto tempo a pasta aberta e as unidades são conferidas.
const DISK_POLL: Duration = Duration::from_secs(2);
/// Largura abaixo da qual o painel esquerdo e parte da barra de status somem.
const NARROW_W: f32 = 700.0;
/// Espera depois da última tecla antes de filtrar a lista.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(220);

#[derive(Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

pub struct GtApp {
    pub ui: Ui,
    /// Acorda a janela a partir de outra thread. Chega em [`GtApp::connect`].
    pub waker: Waker,
    pub ctrl: ExplorerController,
    // Seleção: índices em `state.all_items` (válidos até a próxima carga).
    pub selected: BTreeSet<usize>,
    pub anchor_row: Option<usize>,
    pub cursor_row: Option<usize>,
    /// Medidas da lista desenhada: rolagem, altura e versão das linhas.
    pub(super) list: super::filelist::ListView,
    /// Retângulo de seleção em andamento (arrasto a partir de área vazia).
    pub band: Option<super::filelist::Band>,
    /// Itens da lista sendo arrastados.
    pub drag: Option<super::dragdrop::ItemDrag>,
    /// Índices de origem e destino enquanto o ponteiro reorganiza as abas.
    tab_drag: Option<(usize, usize)>,
    /// Arquivos de outro programa estão sobre a janela.
    pub(super) drop_hint: bool,
    /// Depois do arrasto para outro programa: até quando vigiar a data da pasta atual e a última
    /// vista. O outro programa pode copiar ou mover os itens depois de o botão ser solto.
    pub drag_out_watch: Option<(Instant, Option<std::time::SystemTime>)>,
    pub scroll_to_row: Option<usize>,
    pub(super) offsets: VecDeque<(PathBuf, f32)>,
    pub(super) restore_offset: Option<f32>,
    submitted_address: Option<(u64, String)>,
    /// Endereço em edição; `None` mostra as pastas do caminho.
    pub address: Option<TextEdit>,

    pub search: TextEdit,
    pub search_debounce: Option<Instant>,

    pub(super) selection_totals_cache: Cell<Option<(usize, u64)>>,
    pub menu: Option<ContextMenu>,
    pub modal: Option<Modal>,
    /// O que está digitado no diálogo aberto (nome, caminho ou senha).
    pub modal_text: TextEdit,
    pub network: Option<NetworkForm>,
    pub(super) properties: super::properties::PropertiesState,
    pub(super) sidebar: super::sidebar::SidebarState,
    pub(super) details: super::details::DetailsState,
    pub(super) adv_search: super::pages::SearchForm,
    pub(super) settings_view: super::pages::SettingsState,
    panes: explorer::Panes,
    pub ops_open: bool,
    pub(super) history_view: super::pages::HistoryView,
    /// O painel de operações foi aberto por uma operação (e não pelo usuário): fecha sozinho
    /// quando tudo terminar. Guarda quais operações já tinham erro ao abrir.
    pub ops_auto_close: Option<Vec<u64>>,
    pub dialogs: NativeDialogs,
    /// Avisos à espera do próximo [`View::poll`], que é quem tem o `Tx` para mostrá-los.
    toasts: Vec<Notice>,
    /// Item com o nome em edição na própria linha. O texto fica em `rename_text`.
    pub rename: Option<usize>,
    pub rename_text: TextEdit,
    /// Campo que deve receber o foco assim que aparecer.
    pub focus: Option<&'static str>,
    /// O conteúdo de `state.clipboard_paths` foi recortado (Ctrl+X) → colar move.
    pub clipboard_cut: bool,
    /// A última cópia/recorte daqui também foi publicada na área de transferência do sistema.
    clipboard_on_system: bool,
    paste_request: Request<actions::Paste>,
    path_text_request: Request<(String, usize)>,
    conflicts: VecDeque<TransferConflict>,
    /// Pilha de desfazer (Ctrl+Z).
    pub undo: super::undo::UndoStack,
    /// Pasta do painel esquerdo com foco (árvore/favoritos/unidades): Ctrl+C/X/V agem nela.
    pub nav_focus: Option<PathBuf>,
    /// Busca por digitação na lista (posiciona no item que começa com as letras digitadas).
    pub type_ahead: super::typeahead::TypeAhead,
    pub page: Page,
    last_disk_poll: Instant,
    /// Caminhos a re-selecionar depois de recarregar a pasta (F5, fim de operação…).
    pub(super) reselect: Vec<PathBuf>,
    status_pending_since: Option<Instant>,
    /// Essa espera já passou do prazo e a barra de status avisa.
    status_late: bool,
    update_job: Request<Option<String>>,
    pub(super) threads: usize,
    pub(super) io_threads: usize,
    /// O pedido de fechar espera a edição em andamento.
    close_after_edit: bool,
    /// Último lugar da janela solta. No Wayland o sistema não informa.
    position: Option<(i32, i32)>,
    /// Largura efetiva do explorador, descontando o menu do aplicativo.
    explorer_width: Cell<f32>,
    /// O último tamanho com ela solta, nem maximizada nem em tela cheia.
    normal_size: Cell<(f32, f32)>,
}

impl GtApp {
    pub(super) fn from_state(mut state: AppState) -> Self {
        crate::i18n::set(state.settings.language.lang());
        // Resolva a pasta inicial antes de iniciar a única leitura em segundo plano.
        restore_tabs(&mut state);
        let mut ctrl = ExplorerController::from_state(state);
        // Gravar as preferências (com fsync) fica fora da thread da interface.
        ctrl.start_settings_writer();
        let ui = saved_appearance(&ctrl.state.settings);
        let settings = &ctrl.state.settings;
        let list = super::filelist::ListView::new(settings);
        let mut app = Self {
            ui,
            waker: std::sync::Arc::new(|| {}),
            ctrl,
            selected: BTreeSet::new(),
            anchor_row: None,
            cursor_row: None,
            list,
            band: None,
            drag: None,
            tab_drag: None,
            drop_hint: false,
            drag_out_watch: None,
            scroll_to_row: None,
            offsets: Default::default(),
            restore_offset: None,
            submitted_address: None,
            address: None,
            search: TextEdit::default(),
            search_debounce: None,
            selection_totals_cache: Cell::new(None),
            menu: None,
            modal: None,
            modal_text: TextEdit::default(),
            network: None,
            properties: Default::default(),
            sidebar: Default::default(),
            details: Default::default(),
            adv_search: Default::default(),
            settings_view: Default::default(),
            panes: Default::default(),
            ops_open: false,
            history_view: Default::default(),
            ops_auto_close: None,
            dialogs: NativeDialogs::default(),
            toasts: Vec::new(),
            rename: None,
            rename_text: TextEdit::default(),
            focus: None,
            clipboard_cut: false,
            clipboard_on_system: false,
            paste_request: Request::Idle,
            path_text_request: Request::Idle,
            conflicts: Default::default(),
            undo: Default::default(),
            nav_focus: None,
            type_ahead: Default::default(),
            page: Page::Explorer,
            last_disk_poll: Instant::now(),
            reselect: Vec::new(),
            status_pending_since: None,
            status_late: false,
            update_job: Request::Idle,
            threads: available_threads(),
            io_threads: recommended_io_threads(),
            close_after_edit: false,
            position: None,
            explorer_width: Cell::default(),
            normal_size: Cell::default(),
        };
        app.apply_sidebar_start_state();
        app
    }

    /// A janela existe: as threads de trabalho passam a acordá-la.
    pub(super) fn connect(&mut self, waker: Waker) {
        self.waker = waker.clone();
        self.ctrl.set_notifier(move || waker());
    }

    pub(super) fn select_page(&mut self, page: Page) {
        // "Mostrar no Explorador" abre a lista diretamente. Pelo menu, sair
        // da pesquisa descarta as prévias e mantém os critérios para repetir.
        if self.page == Page::Search && page != Page::Search {
            self.exit_advanced_search();
        }
        self.page = page;
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(match kind {
            ToastKind::Info => Notice::info(text),
            ToastKind::Success => Notice::success(text),
            ToastKind::Warning => Notice::warning(text),
            ToastKind::Error => Notice::error(text),
        });
    }
}

impl View for GtApp {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn view(&self, k: &Kit, cx: &mut Cx<Self>, layer: &mut Vec<El>) -> El {
        let size = (cx.window_width(), cx.window_height());
        if !cx.is_maximized() && !cx.is_full_screen() {
            self.normal_size.set(size);
        }
        let nav = Nav::new(
            "GT Files",
            &icons::FOLDER_FILL,
            self.page,
            Self::select_page,
        )
        .item(Page::Explorer, &icon::FOLDER, t!("Explorador", "Explorer"))
        .item(
            Page::Search,
            &icon::MAGNIFYING_GLASS,
            t!("Pesquisa", "Search"),
        )
        .item(
            Page::Operations,
            &icons::STACK,
            t!("Operações", "Operations"),
        )
        .count(self.ctrl.state.active_operation_count())
        .footer(Page::Settings, &icon::GEAR, t!("Configurações", "Settings"))
        .footer(Page::About, &icon::INFO, t!("Sobre", "About"))
        .collapsible(self);
        let width = nav.content_width(cx);
        self.explorer_width.set(width + 48.0);
        let page = match self.page {
            Page::Explorer => {
                // O explorador ocupa também as margens de uma página comum.
                let size = (width + 48.0, cx.window_height());
                self.explorer_page(k, size, layer)
            }
            Page::Search => self.search_page(k, width, layer).build(k),
            Page::Operations => self.operations_page(k, width, layer).build(k),
            Page::Settings => self.settings_page(k, layer).build(k),
            Page::About => self.about_page(k).build(k),
        };
        self.show_properties(k, layer);
        self.network_window(k, layer);
        self.show_modal(k, layer);
        self.current_folder_zone(nav.build(k, cx, page), k)
    }

    /// Roda depois de cada evento, quando uma thread acorda a janela e nos prazos marcados aqui.
    fn poll(&mut self, _clock: f64, tx: &mut Tx) -> bool {
        let mut changed = self.pump_events(tx);
        changed |= self.handle_dialog_outcomes();
        changed |= self.poll_status(tx);
        changed |= self.poll_properties(tx);
        changed |= self.poll_network(tx);
        changed |= self.poll_details(tx);
        changed |= self.poll_settings(tx);
        changed |= self.poll_history(tx);
        changed |= self.poll_search_input(tx);
        changed |= self.poll_result_sort(tx);
        changed |= self.watch_drag_out(tx);
        self.scroll_dragged_list(tx);
        changed |= self.poll_disks(tx);
        changed |= self.sync_list(tx);
        self.sync_appearance();
        self.close_when_idle(tx);
        for notice in std::mem::take(&mut self.toasts) {
            self.ui.notify(notice, tx);
            changed = true;
        }
        if let Some(key) = self.focus.take() {
            tx.focus_when_shown(key, false);
        }
        changed
    }
}

impl GtApp {
    /// Filtra a lista quando a pessoa para de digitar na busca.
    fn poll_search_input(&mut self, tx: &mut Tx) -> bool {
        let Some(typed) = self.search_debounce else {
            return false;
        };
        if let Some(left) = SEARCH_DEBOUNCE.checked_sub(typed.elapsed()) {
            tx.wake_after_key(WakeKey::new(4), left + Duration::from_millis(1));
            return false;
        }
        self.search_debounce = None;
        self.apply_search_input();
        true
    }

    /// Mudanças na pasta aberta e nas unidades, a cada 2 segundos.
    fn poll_disks(&mut self, tx: &mut Tx) -> bool {
        let elapsed = self.last_disk_poll.elapsed();
        if elapsed < DISK_POLL {
            tx.wake_after_key(WakeKey::new(1), DISK_POLL - elapsed);
            return false;
        }
        self.last_disk_poll = Instant::now();
        tx.wake_after_key(WakeKey::new(1), DISK_POLL);
        self.ctrl.poll_storage_hotplug();
        if self.rename.is_none() && self.modal.is_none() && self.ctrl.directory_changed() {
            self.reload_keep_selection();
            return true;
        }
        false
    }
}

/// Tema, cor e idioma das preferências. O menu lateral começa recolhido, só com os ícones.
fn saved_appearance(settings: &ExplorerSettings) -> Ui {
    let mut ui = Ui::new(match settings.theme_mode {
        ThemeMode::System => ColorScheme::System,
        ThemeMode::Light => ColorScheme::Light,
        ThemeMode::Dark => ColorScheme::Dark,
    });
    ui.set_accent(settings.accent_color);
    ui.set_language(match settings.language {
        Saved::System => Language::System,
        Saved::Portuguese => Language::Portuguese,
        Saved::English => Language::English,
    });
    ui.collapse_menu();
    ui
}

/// Pasta pedida na linha de comando ou, sem ela, as abas da sessão anterior.
fn restore_tabs(state: &mut AppState) {
    if let Some(arg) = first_path_arg() {
        let path = crate::core::paths::parse_uri_list(&arg)
            .into_iter()
            .next()
            .unwrap_or_else(|| {
                crate::core::paths::expand_user_path_with_home(
                    &arg,
                    &crate::platform::paths::home_dir(),
                )
            });
        if let Some(dir) = path.ancestors().take(2).find(|p| p.is_dir()) {
            state.active_tab_mut().current_path = normalize_lexical(dir);
        }
    } else {
        let saved: Vec<_> = state
            .settings
            .last_tabs
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .take(24)
            .collect();
        if let Some((first, rest)) = saved.split_first() {
            let active = state.settings.last_active_tab.min(rest.len());
            state.active_tab_mut().current_path.clone_from(first);
            for p in rest {
                state.open_new_tab(p.clone());
            }
            state.switch_tab(active);
        }
    }
}

/// Primeiro argumento que é um caminho (ignora `--config <arquivo>` e outras opções).
fn first_path_arg() -> Option<String> {
    // Num teste ou numa captura os argumentos são de quem roda o app.
    if cfg!(test) || kit_rune::rune::is_headless() {
        return None;
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--config" {
            args.next();
            continue;
        }
        if a.starts_with("--") {
            continue;
        }
        return Some(a);
    }
    None
}
