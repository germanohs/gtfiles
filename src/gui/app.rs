//! Estado da interface e a sua criação a partir das preferências e da linha de comando.
mod actions;
mod automation;
mod details;
mod events;
mod explorer;
mod frame;
mod geometry;
mod navigation;
mod shortcuts;
mod status_bar;
mod toasts;
mod toolbar;

use eframe::egui::{self, Color32};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

pub use self::toasts::{Toast, ToastKind};
use super::background::Request;
use super::desktop::NativeDialogs;
use super::modals::Modal;
use super::network_dialog::NetworkForm;
use super::pages::{AdvancedSearchForm, Page};
use super::properties::PropertiesWindow;
use crate::app::controller::ExplorerController;
pub use crate::app::state::Transfer;
use crate::core::parallel::{available_threads, recommended_io_threads};
use crate::core::paths::normalize_lexical;
use crate::fluent;

/// Abaixo desta largura de área útil, barras quebram em linhas e o painel de pastas some.
const NARROW_W: f32 = 700.0;

pub struct GtApp {
    pub ctrl: ExplorerController,
    // Seleção: índices em `state.all_items` (válidos até a próxima carga).
    pub selected: BTreeSet<usize>,
    pub anchor_row: Option<usize>,
    pub cursor_row: Option<usize>,
    /// Retângulo de seleção em andamento na lista de arquivos (arrasto a partir de área vazia).
    pub band: Option<super::filelist::Band>,
    /// Itens da lista sendo arrastados para outra pasta.
    pub drag: Option<super::dragdrop::ItemDrag>,
    /// O arrasto saiu da janela e está com o sistema; ao terminar, a lista é lida de novo.
    #[cfg(target_os = "linux")]
    pub native_drag: super::native_drag::NativeDrag,
    pub dragged_out: bool,
    /// Depois do arrasto para fora: até quando vigiar a data da pasta atual e a última vista. O
    /// outro programa pode copiar ou mover os itens depois de o botão ser solto.
    pub drag_out_watch: Option<(std::time::Instant, Option<std::time::SystemTime>)>,
    pub scroll_to_row: Option<usize>,
    pub(super) offsets: std::collections::VecDeque<(PathBuf, f32)>,
    pub(super) restore_offset: Option<f32>,
    submitted_address: Option<(u64, String)>,

    pub address_edit: Option<String>,
    pub focus_address: bool,
    pub search_input: String,
    pub focus_search: bool,
    pub search_debounce: Option<Instant>,

    pub show_details: bool,
    // Prévia de um único arquivo e alvo de symlink, invalidados ao trocar de seleção ou recarregar.
    preview: Option<details::ItemPreview>,
    cargo_dir_cache: Option<(PathBuf, bool)>,
    pub(super) selection_totals_cache: Option<(usize, u64)>,
    pub modal: Option<Modal>,
    pub properties: Vec<PropertiesWindow>,
    pub next_window_id: u64,
    pub adv_search: AdvancedSearchForm,
    pub ops_open: bool,
    /// O painel de operações foi aberto por uma operação (e não pelo usuário): fecha sozinho
    /// quando tudo terminar. Guarda quantas operações com erro havia ao abrir.
    pub ops_auto_close: Option<usize>,
    pub network: Option<NetworkForm>,
    pub(super) drive: super::drive::DrivePanel,
    pub dialogs: NativeDialogs,
    pub toasts: Vec<Toast>,
    pub rename: Option<(usize, String, bool)>,
    /// O conteúdo de `state.clipboard_paths` foi recortado (Ctrl+X) → colar move.
    pub clipboard_cut: bool,
    /// A última cópia/recorte daqui também foi publicada na área de transferência do sistema.
    clipboard_on_system: bool,
    paste_request: Request<actions::Paste>,
    conflicts: std::collections::VecDeque<crate::app::state::TransferConflict>,
    status_pending_since: Option<Instant>,
    /// Pilha de desfazer (Ctrl+Z).
    pub undo: super::undo::UndoStack,
    /// Pasta do painel esquerdo com foco (árvore/favoritos/unidades): Ctrl+C/X/V agem nela.
    pub nav_focus: Option<PathBuf>,
    /// Busca por digitação na lista (posiciona no item que começa com as letras digitadas).
    pub type_ahead: super::typeahead::TypeAhead,
    /// NavigationView (padrão WinUI 3) e página atual.
    pub nav: fluent::NavState,
    pub page: Page,
    /// Árvore de pastas: subpastas já lidas, nós expandidos e pedidos em andamento.
    pub tree_children: std::collections::HashMap<PathBuf, std::sync::Arc<Vec<(String, PathBuf)>>>,
    pub tree_expanded: std::collections::HashSet<PathBuf>,
    pub tree_pending: std::collections::HashMap<u64, PathBuf>,

    pub icon_tex: egui::TextureHandle,
    pub(super) accent_base: Color32,
    pub(super) accent_request: Request<Option<Color32>>,
    last_hotplug_poll: Instant,
    last_geometry_save: Instant,
    pub threads: usize,
    /// A janela abriu em X11/XWayland (posição pode ser lida/definida).
    pub on_x11: bool,
    /// Situação da regra de janela do KDE (lida uma vez; relida depois de criar a regra).
    pub kwin_rule: Option<super::desktop::KwinRule>,
    /// Resultado da última tentativa de criar a regra: (deu erro?, mensagem).
    pub kwin_message: Option<(bool, String)>,
    /// Criação da regra em andamento: os comandos do KDE rodam fora do frame.
    pub(super) kwin_job: Request<bool>,
    /// Consulta de versão nova no GitHub, iniciada pela barra de status.
    pub(super) update_job: Request<Option<String>>,
    /// Posição pedida ao abrir e a diferença que o gerenciador de janelas aplicou (barra de título).
    requested_pos: Option<(f32, f32)>,
    pos_delta: Option<(f32, f32)>,
    pub io_threads: usize,
    quit_confirmed: bool,
    close_after_edit: bool,
    frame_no: u64,
    /// Caminhos a re-selecionar depois de recarregar a pasta (F5, fim de operação…).
    pub(super) reselect: Vec<PathBuf>,
    shot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Teste de cópia automatizado (`GT_SCENE=copy`): início e quadro da captura final.
    bench: Option<(Instant, Option<u64>)>,
}

impl GtApp {
    pub(super) fn from_state(
        cc: &eframe::CreationContext<'_>,
        mut state: crate::app::state::AppState,
    ) -> Self {
        // Resolva a pasta inicial antes de iniciar a única leitura em segundo plano.
        restore_tabs(&mut state);
        let mut ctrl = ExplorerController::from_state(state);
        // Gravar as preferências (com fsync) fica fora da thread da interface.
        ctrl.start_settings_writer();
        super::install_theme(&cc.egui_ctx, ctrl.state.settings.theme_mode);
        let ctrl_x11 = ctrl.state.settings.window_use_x11;
        let ctrl_pos = match (ctrl.state.settings.window_x, ctrl.state.settings.window_y) {
            (Some(x), Some(y)) => Some((x as f32, y as f32)),
            _ => None,
        };
        let repaint_ctx = cc.egui_ctx.clone();
        ctrl.set_notifier(move || repaint_ctx.request_repaint());
        let show_details =
            ctrl.state.settings.show_details_panel && ctrl.state.settings.window_width >= 1200;
        Self {
            ctrl,
            selected: BTreeSet::new(),
            anchor_row: None,
            cursor_row: None,
            band: None,
            drag: None,
            #[cfg(target_os = "linux")]
            native_drag: super::native_drag::NativeDrag::new(cc),
            dragged_out: false,
            drag_out_watch: None,
            scroll_to_row: None,
            offsets: Default::default(),
            restore_offset: None,
            submitted_address: None,
            address_edit: None,
            focus_address: false,
            search_input: String::new(),
            focus_search: false,
            search_debounce: None,
            show_details,
            preview: None,
            cargo_dir_cache: None,
            selection_totals_cache: None,
            modal: None,
            properties: Vec::new(),
            next_window_id: 1,
            adv_search: AdvancedSearchForm::default(),
            ops_open: false,
            ops_auto_close: None,
            network: None,
            drive: Default::default(),
            dialogs: NativeDialogs::default(),
            toasts: Vec::new(),
            rename: None,
            clipboard_cut: false,
            clipboard_on_system: false,
            paste_request: Request::Idle,
            conflicts: Default::default(),
            status_pending_since: None,
            undo: Default::default(),
            nav_focus: None,
            type_ahead: Default::default(),
            nav: fluent::NavState {
                collapsed: true,
                overlay: false,
            },
            page: Page::Explorer,
            tree_children: Default::default(),
            tree_expanded: Default::default(),
            tree_pending: Default::default(),
            icon_tex: load_icon(&cc.egui_ctx),
            accent_base: fluent::ACCENT_BLUE,
            accent_request: if cfg!(target_os = "linux") {
                Request::start(&cc.egui_ctx, || Ok(fluent::system_accent()))
            } else {
                Request::Idle
            },
            last_hotplug_poll: Instant::now(),
            last_geometry_save: Instant::now(),
            threads: available_threads(),
            on_x11: super::running_on_x11(ctrl_x11),
            kwin_rule: None,
            kwin_message: None,
            kwin_job: Request::Idle,
            update_job: Request::Idle,
            requested_pos: ctrl_pos,
            pos_delta: None,
            io_threads: recommended_io_threads(),
            quit_confirmed: false,
            close_after_edit: false,
            frame_no: 0,
            reselect: Vec::new(),
            shot_done: Default::default(),
            bench: None,
        }
    }
}

fn load_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let icon = super::app_icon();
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    ctx.load_texture("gt-app-icon", image, egui::TextureOptions::LINEAR)
}

/// Pasta pedida na linha de comando ou, sem ela, as abas da sessão anterior.
fn restore_tabs(state: &mut crate::app::state::AppState) {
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
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--config" {
            args.next();
            continue;
        }
        if a.starts_with("--") || (cfg!(target_os = "macos") && a.starts_with("-psn_")) {
            continue;
        }
        return Some(a);
    }
    None
}
