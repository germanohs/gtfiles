//! Estado da interface e quadro principal (barra superior, abas, painéis, atalhos).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Key, Layout, Margin, Modifiers, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, Vec2,
};

use super::desktop::{self, DialogOutcome, DialogPurpose, NativeDialogs};
use super::pages::Page;
use crate::fluent;
use super::icons as I;
use super::modals::Modal;
use super::windows::{AdvancedSearchForm, NetworkForm, PrefsDraft, PropertiesWindow};
use crate::app::controller::ExplorerController;
use crate::app::file_operations::{detect_paste_conflicts, normalize_lexical, CopyConflictMode};
use crate::core::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};
use crate::build_info;
use crate::core::models::{build_breadcrumbs, format_integer, format_size, ExplorerItem};
use crate::core::parallel::{available_threads, recommended_io_threads};

/// Notificação flutuante breve.
pub struct Toast {
    pub text: String,
    pub color: Color32,
    pub icon: &'static str,
    pub born: Instant,
}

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
    pub(super) offsets: std::collections::VecDeque<(PathBuf,f32)>,
    pub(super) restore_offset: Option<f32>,
    submitted_address: Option<(u64,String)>,
    pub seen_load_version: u64,

    pub address_edit: Option<String>,
    pub focus_address: bool,
    pub search_input: String,
    pub focus_search: bool,
    pub search_debounce: Option<Instant>,

    pub show_details: bool,
    // Prévia de um único arquivo, invalidada ao trocar de seleção ou recarregar a pasta.
    preview: Option<(u64, PathBuf, String)>,
    pub show_sidebar: bool,
    pub modal: Option<Modal>,
    pub properties: Vec<PropertiesWindow>,
    pub next_window_id: u64,
    pub adv_search: AdvancedSearchForm,
    pub adv_search_open: bool,
    pub results_open: bool,
    pub ops_open: bool,
    /// O painel de operações foi aberto por uma operação (e não pelo usuário): fecha sozinho
    /// quando tudo terminar. Guarda quantas operações com erro havia ao abrir.
    pub ops_auto_close: Option<usize>,
    pub prefs: Option<PrefsDraft>,
    pub about_open: bool,
    pub network: Option<NetworkForm>,
    pub(super) drive: super::drive::DrivePanel,
    pub dialogs: NativeDialogs,
    pub toasts: Vec<Toast>,
    pub rename: Option<(usize, String, bool)>,
    /// O conteúdo de `state.clipboard_paths` foi recortado (Ctrl+X) → colar move.
    pub clipboard_cut: bool,
    /// A última cópia/recorte daqui também foi publicada na área de transferência do sistema.
    clipboard_on_system: bool,
    /// Pilha de desfazer (Ctrl+Z).
    pub undo: super::undo::UndoStack,
    /// Pasta do painel esquerdo com foco (árvore/favoritos/unidades): Ctrl+C/X/V agem nela.
    pub nav_focus: Option<PathBuf>,
    /// Busca por digitação na lista (posiciona no item que começa com as letras digitadas).
    pub type_ahead: super::typeahead::TypeAhead,
    /// NavigationView (padrão WinUI 3) e página atual.
    pub nav: fluent::NavState,
    pub page: Page,
    /// Modo "escolher lugares visíveis" da barra lateral.
    pub edit_places: bool,
    /// Árvore de pastas: subpastas já lidas, nós expandidos e pedidos em andamento.
    pub tree_children: std::collections::HashMap<PathBuf, std::sync::Arc<Vec<(String, PathBuf)>>>,
    pub tree_expanded: std::collections::HashSet<PathBuf>,
    pub tree_pending: std::collections::HashMap<u64, PathBuf>,

    pub icon_tex: egui::TextureHandle,
    last_hotplug_poll: Instant,
    last_geometry_save: Instant,
    pub frame_ms: f32,
    pub threads: usize,
    /// A janela abriu em X11/XWayland (posição pode ser lida/definida).
    pub on_x11: bool,
    /// Situação da regra de janela do KDE (lida uma vez; relida depois de criar a regra).
    pub kwin_rule: Option<super::desktop::KwinRule>,
    /// Resultado da última tentativa de criar a regra: (deu erro?, mensagem).
    pub kwin_message: Option<(bool, String)>,
    /// Posição pedida ao abrir e a diferença que o gerenciador de janelas aplicou (barra de título).
    requested_pos: Option<(f32, f32)>,
    pos_delta: Option<(f32, f32)>,
    pub io_threads: usize,
    quit_confirmed: bool,
    frame_no: u64,
    /// Caminhos a re-selecionar depois de recarregar a pasta (F5, fim de operação…).
    pub(super) reselect: Vec<PathBuf>,
    shot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Teste de cópia automatizado (`GT_SCENE=copy`): início e quadro da captura final.
    bench: Option<(Instant, Option<u64>)>,
}

/// Largura livre da linha de endereço a partir da qual o botão do terminal mostra o rótulo.
const TERMINAL_LABEL_MIN_W: f32 = 720.0;
fn terminal_tip() -> &'static str {
    t!("Abrir esta pasta no terminal (Shift+F4)", "Open this folder in the terminal (Shift+F4)")
}

impl GtApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::from_state(cc, crate::app::state::AppState::new())
    }

    pub(super) fn from_state(
        cc: &eframe::CreationContext<'_>,
        mut state: crate::app::state::AppState,
    ) -> Self {
        // Resolva a pasta inicial antes de iniciar a única leitura em segundo plano.
        if let Some(arg) = first_path_arg() {
            let path = crate::core::paths::parse_uri_list(&arg)
                .into_iter()
                .next()
                .unwrap_or_else(|| crate::linux_desktop::expand_user_path(&arg));
            if let Some(dir) = path.ancestors().take(2).find(|p| p.is_dir()) {
                state.current_path = normalize_lexical(dir);
                state.sync_active_tab_from_state();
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
                state.current_path.clone_from(first);
                state.sync_active_tab_from_state();
                for p in rest {
                    state.open_new_tab(p.clone());
                }
                state.switch_tab(active);
            }
        }
        let ctrl = ExplorerController::from_state(state);
        super::install_theme(&cc.egui_ctx, ctrl.state.settings.theme_mode);
        let ctrl_x11 = ctrl.state.settings.window_use_x11;
        let ctrl_pos = match (ctrl.state.settings.window_x, ctrl.state.settings.window_y) {
            (Some(x), Some(y)) => Some((x as f32, y as f32)),
            _ => None,
        };
        let repaint_ctx = cc.egui_ctx.clone();
        ctrl.set_notifier(move || repaint_ctx.request_repaint());
        let icon = super::app_icon();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let icon_tex = cc
            .egui_ctx
            .load_texture("gt-app-icon", image, egui::TextureOptions::LINEAR);
        let show_details = ctrl.state.settings.show_details_panel && ctrl.state.settings.window_width >= 1200;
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
            seen_load_version: 0,
            address_edit: None,
            focus_address: false,
            search_input: String::new(),
            focus_search: false,
            search_debounce: None,
            show_details,
            preview: None,
            show_sidebar: true,
            modal: None,
            properties: Vec::new(),
            next_window_id: 1,
            adv_search: AdvancedSearchForm::default(),
            adv_search_open: false,
            results_open: false,
            ops_open: false,
            ops_auto_close: None,
            prefs: None,
            about_open: false,
            network: None,
            drive: Default::default(),
            dialogs: NativeDialogs::default(),
            toasts: Vec::new(),
            rename: None,
            clipboard_cut: false,
            clipboard_on_system: false,
            undo: Default::default(),
            nav_focus: None,
            type_ahead: Default::default(),
            nav: fluent::NavState { collapsed: true, overlay: false },
            page: Page::Explorer,
            edit_places: false,
            tree_children: Default::default(),
            tree_expanded: Default::default(),
            tree_pending: Default::default(),
            icon_tex,
            last_hotplug_poll: Instant::now(),
            last_geometry_save: Instant::now(),
            frame_ms: 0.0,
            threads: available_threads(),
            on_x11: super::running_on_x11(ctrl_x11),
            kwin_rule: None,
            kwin_message: None,
            requested_pos: ctrl_pos,
            pos_delta: None,
            io_threads: recommended_io_threads(),
            quit_confirmed: false,
            frame_no: 0,
            reselect: Vec::new(),
            shot_done: Default::default(),
            bench: None,
        }
    }

    // ───────────────────────────── utilidades de estado ─────────────────────────────

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let (color, icon) = match kind {
            ToastKind::Info => (fluent::accent().fill, I::INFO),
            ToastKind::Success => (fluent::pal().success, I::CHECK_CIRCLE),
            ToastKind::Warning => (fluent::pal().caution, I::WARNING),
            ToastKind::Error => (fluent::pal().critical, I::X_CIRCLE),
        };
        self.toasts.push(Toast {
            text: text.into(),
            color,
            icon,
            born: Instant::now(),
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub(super) fn selection(&self) -> impl Iterator<Item = &ExplorerItem> {
        self.selected
            .iter()
            .filter_map(|&i| self.ctrl.state.all_items.get(i))
    }

    pub fn selected_items(&self) -> Vec<&ExplorerItem> {
        self.selection().collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().map(|i| i.full_path.clone()).collect()
    }

    fn selection_totals(&self) -> (usize, u64) {
        let st = &self.ctrl.state;
        if self.selected.len() == st.all_items.len() && st.visible.len() == st.all_items.len() {
            return (st.dir_count, st.visible_bytes);
        }
        self.selection().fold((0, 0), |(dirs, bytes), item| {
            if item.is_directory {
                (dirs + 1, bytes)
            } else {
                (dirs, bytes + item.size)
            }
        })
    }

    pub fn clear_selection(&mut self) {
        self.preview = None;
        // Mexer na seleção da lista tira o foco do painel esquerdo: Ctrl+C/X/V voltam a agir na lista.
        self.nav_focus = None;
        self.selected.clear();
        self.anchor_row = None;
        self.cursor_row = None;
        self.rename = None;
    }

    /// Solicita a navegação. O resultado de leitura chega em segundo plano.
    pub fn navigate(&mut self, path: PathBuf) -> bool {
        let before = self.ctrl.state.load_version;
        self.ctrl.navigate(path, true);
        if self.ctrl.state.load_version == before {
            // Pasta removida ou inacessível (ex.: favorito antigo): fica onde está e avisa.
            let msg = self.ctrl.state.status.clone();
            self.toast(msg, ToastKind::Error);
            return false;
        }
        self.after_navigation();
        true
    }

    /// Sobe/volta/avança e já deixa selecionada (e visível) a pasta de onde se veio,
    /// como no Dolphin e no Explorer do Windows.
    pub fn nav_up(&mut self) {
        self.nav_step(ExplorerController::go_up);
    }

    pub fn nav_back(&mut self) {
        self.nav_step(ExplorerController::go_back);
    }

    pub fn nav_forward(&mut self) {
        self.nav_step(ExplorerController::go_forward);
    }

    fn nav_step(&mut self, step: fn(&mut ExplorerController)) {
        let from = self.ctrl.state.current_path.clone();
        let before = self.ctrl.state.load_version;
        step(&mut self.ctrl);
        if self.ctrl.state.load_version == before {
            return; // sem para onde ir (raiz, histórico vazio): a seleção fica como está
        }
        self.after_navigation();
        self.reselect_after_nav(from);
    }

    fn reselect_after_nav(&mut self, from: PathBuf) {
        let cur = &self.ctrl.state.current_path;
        if *cur == from {
            return;
        }
        // Veio de uma subpasta (ou de algo dentro dela): seleciona o item filho direto.
        if let Ok(rest) = from.strip_prefix(cur)
            && let Some(first) = rest.components().next()
        {
            self.reselect = vec![cur.join(first.as_os_str())];
        }
    }

    pub fn after_navigation(&mut self) {
        self.clear_selection();
        self.reselect.clear();
        self.search_input = self.ctrl.state.search_text.clone();
        self.address_edit = None;
        self.scroll_to_row = Some(0);
        self.restore_offset = self.offsets.iter().find(|(p,_)| *p == self.ctrl.state.current_path).map(|x| x.1);
    }

    pub fn open_item(&mut self, item: &ExplorerItem) {
        self.open_path(item.full_path.clone(), item.is_directory);
    }

    pub(super) fn open_path(&mut self, path: PathBuf, is_directory: bool) {
        if is_directory && !crate::core::paths::is_application_bundle(&path) {
            self.navigate(path);
        } else if let Err(err) = crate::platform::desktop::open_with_default_app(&path) {
            self.toast(
                tf!("Não foi possível abrir: {err}", "Could not open: {err}"),
                ToastKind::Error,
            );
        }
    }

    pub fn open_selected(&mut self) {
        if self.selected.len() == 1 {
            let selected = self
                .selection()
                .next()
                .map(|i| (i.full_path.clone(), i.is_directory));
            if let Some((path, dir)) = selected {
                self.open_path(path, dir);
            }
        } else {
            for item in self.selection().filter(|i| !i.is_directory).take(16) {
                let _ = crate::platform::desktop::open_with_default_app(&item.full_path);
            }
        }
    }

    pub fn copy_path_text(&mut self, ctx: &egui::Context, paths: &[PathBuf]) {
        if paths.is_empty() { return; }
        self.ctrl.state.clipboard_paths.clear();
        self.clipboard_cut = false;
        self.clipboard_on_system = false;
        ctx.copy_text(paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n"));
        self.toast(t!("Caminho copiado como texto", "Path copied as text"), ToastKind::Info);
    }

    pub fn copy_selection_to_clipboard(&mut self) {
        self.put_selection_on_clipboard(false);
    }

    pub fn cut_selection_to_clipboard(&mut self) {
        self.put_selection_on_clipboard(true);
    }

    fn put_selection_on_clipboard(&mut self, cut: bool) {
        let paths = self.selected_paths();
        self.put_paths_on_clipboard(paths, cut);
    }

    /// Copia/recorta caminhos quaisquer (lista de arquivos ou item do painel esquerdo).
    pub fn put_paths_on_clipboard(&mut self, paths: Vec<PathBuf>, cut: bool) {
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        let system = desktop::clipboard_copy_paths(&paths, cut);
        self.ctrl.state.clipboard_paths = paths;
        self.clipboard_cut = cut;
        self.clipboard_on_system = system;
        let verb = if cut { t!("recortado(s)", "cut") } else { t!("copiado(s)", "copied") };
        let hint = if !system {
            t!("somente no GT Files", "GT Files only")
        } else if cut {
            t!("cole para mover", "paste to move")
        } else {
            t!("Cole aqui ou em outro programa compatível", "Paste here or in another compatible app")
        };
        self.toast(tf!("{n} item(ns) {verb} — {hint}", "{n} item(s) {verb} — {hint}"), ToastKind::Info);
    }

    /// Cola na pasta atual (ou em `into`, quando colado sobre uma pasta).
    /// Recortado aqui (Ctrl+X) ou no Dolphin/Nautilus → MOVE; copiado → COPIA.
    pub fn paste_into(&mut self, into: Option<PathBuf>, as_root: bool) {
        let sys = desktop::clipboard_read_files();
        let (paths, cut) = paste_source(sys, &self.ctrl.state.clipboard_paths, self.clipboard_cut, self.clipboard_on_system);
        if paths.is_empty() {
            self.toast(t!("A área de transferência não contém arquivos.", "The clipboard does not contain files."), ToastKind::Warning);
            return;
        }
        let target = into.unwrap_or_else(|| self.ctrl.state.current_path.clone());
        let kind = if cut { Transfer::Move } else { Transfer::Copy };
        if cut {
            // Um recorte só pode ser colado uma vez.
            self.ctrl.state.clipboard_paths.clear();
            self.clipboard_cut = false;
        }
        self.transfer(paths, target, kind, as_root);
    }

    pub fn paste(&mut self, as_root: bool) {
        self.paste_into(None, as_root);
    }

    /// Copia (ou move) `paths` para `target`, perguntando o que fazer se houver nomes iguais.
    pub fn import_paths(&mut self, paths: Vec<PathBuf>, target: PathBuf, as_root: bool) {
        self.transfer(paths, target, Transfer::Copy, as_root);
    }

    pub fn transfer(&mut self, paths: Vec<PathBuf>, target: PathBuf, kind: Transfer, as_root: bool) {
        if paths.is_empty() {
            return;
        }
        let target = normalize_lexical(&target);
        if !target.is_dir() {
            self.toast(tf!("Destino inválido: {}", "Invalid destination: {}", target.display()), ToastKind::Error);
            return;
        }
        // Mover para a mesma pasta não faz nada; mover uma pasta para dentro dela é bloqueado.
        if kind == Transfer::Move {
            if paths.iter().all(|p| p.parent() == Some(target.as_path())) {
                self.toast(t!("Os itens já estão nesta pasta.", "The items are already in this folder."), ToastKind::Info);
                return;
            }
            if let Some(p) = paths.iter().find(|p| target.starts_with(p)) {
                self.modal = Some(Modal::Message {
                    title: t!("Não é possível mover", "Cannot move").into(),
                    body: tf!("{} não pode ser movido para dentro dele mesmo.", "{} cannot be moved into itself.", p.display()),
                    error: true,
                });
                return;
            }
        }
        let conflicts = detect_paste_conflicts(&paths, &target);
        if conflicts.is_empty() {
            self.start_transfer(paths, target, kind, CopyConflictMode::Rename, as_root);
        } else {
            self.modal = Some(Modal::CopyConflict {
                paths,
                target,
                conflicts,
                as_root,
                kind,
            });
        }
    }

    pub fn start_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        target: PathBuf,
        kind: Transfer,
        mode: CopyConflictMode,
        as_root: bool,
    ) {
        let pending = (!as_root).then(|| super::undo::PendingTransfer {
            kind,
            before: super::undo::snapshot_names(&target),
            target: target.clone(),
            sources: paths.clone(),
        });
        let id = match (kind, as_root) {
            (Transfer::Copy, false) => self.ctrl.start_copy(paths, target, mode),
            (Transfer::Copy, true) => self.ctrl.start_root_copy(paths, target, mode),
            (Transfer::Move, false) => self.ctrl.start_move(paths, target, mode),
            (Transfer::Move, true) => self.ctrl.start_root_move(paths, target, mode),
        };
        if let (Some(id), Some(pending)) = (id, pending) {
            self.undo.pending.insert(id, pending);
        }
        self.show_ops_panel();
    }

    pub fn request_delete(&mut self, as_root: bool) {
        let paths = self.selected_paths();
        if !paths.is_empty() {
            self.modal = Some(Modal::ConfirmDelete { paths, as_root });
        }
    }

    pub fn open_properties(&mut self, paths: Vec<PathBuf>) {
        let id = self.next_window_id;
        self.next_window_id += 1;
        let target = if paths.is_empty() {
            vec![self.ctrl.state.current_path.clone()]
        } else {
            paths
        };
        let workers = self
            .ctrl
            .state
            .settings
            .copy_scanners
            .max(self.io_threads);
        self.properties.push(PropertiesWindow::new(id, target, workers));
    }

    /// Abre a pasta atual no terminal padrão do sistema.
    pub fn open_terminal_here(&mut self) {
        let dir = self.ctrl.state.current_path.clone();
        self.open_terminal_at(&dir);
    }

    /// Abre o terminal em `dir` já executando `command`, com a saída ao vivo.
    pub fn run_in_terminal_at(&mut self, dir: &std::path::Path, command: &str) {
        if let Err(msg) = crate::platform::desktop::run_in_terminal(dir, command) {
            self.toast(&msg, ToastKind::Error);
        }
    }

    /// Itens de terminal dos menus de pasta: abrir o terminal em `dir` e, se a pasta for um
    /// projeto Rust (tem `Cargo.toml`), compilar nela com a saída visível no terminal.
    pub fn terminal_menu_items(&mut self, ui: &mut egui::Ui, dir: &std::path::Path, shortcut: &str) {
        // Quais itens aparecem é escolha do usuário (Configurações → Menu das pastas: terminal).
        let is_cargo = dir.join("Cargo.toml").is_file();
        for (key, label, command) in crate::core::settings::TERMINAL_MENU {
            let label = crate::core::settings::terminal_menu_label(key, label);
            if !self.ctrl.state.settings.terminal_menu.iter().any(|k| k == key) {
                continue;
            }
            match command {
                None => {
                    if fluent::menu_item(ui, Some(I::TERMINAL_WINDOW), label, shortcut).clicked() {
                        self.open_terminal_at(dir);
                        ui.close();
                    }
                }
                Some(cmd) if is_cargo => {
                    if fluent::menu_item(ui, Some(I::TERMINAL_WINDOW), &tf!("{label} (no terminal)", "{label} (in the terminal)"), "").clicked() {
                        self.run_in_terminal_at(dir, cmd);
                        ui.close();
                    }
                }
                Some(_) => {}
            }
        }
    }

    /// Abre `dir` no terminal padrão e avisa se nenhum terminal abriu.
    pub fn open_terminal_at(&mut self, dir: &std::path::Path) {
        if let Err(msg) = crate::platform::desktop::open_terminal(dir) {
            self.toast(&msg, ToastKind::Error);
        }
    }

    pub fn open_volume_properties(&mut self, volume: crate::platform::StorageVolume) {
        let id = self.next_window_id;
        self.next_window_id += 1;
        self.properties.push(PropertiesWindow::new_volume(id, volume));
    }

    pub fn begin_rename_selected(&mut self) {
        if self.selected.len() == 1 {
            let idx = *self.selected.iter().next().unwrap();
            if let Some(item) = self.ctrl.state.all_items.get(idx) {
                self.rename = Some((idx, item.name.clone(), true));
            }
        }
    }

    /// Recarrega a pasta mantendo a seleção atual (por caminho).
    pub fn reload_keep_selection(&mut self) {
        self.restore_offset = self
            .offsets
            .iter()
            .find(|(p, _)| *p == self.ctrl.state.current_path)
            .map(|x| x.1);
        self.reselect = self
            .selection()
            .take(20_000)
            .map(|i| i.full_path.clone())
            .collect();
        self.selected.clear();
        self.ctrl.reload();
    }

    pub fn select_all(&mut self) {
        self.preview = None;
        self.nav_focus = None;
        self.selected = self.ctrl.state.visible.iter().copied().collect();
    }

    fn apply_search_input(&mut self) {
        if self.search_input != self.ctrl.state.search_text {
            let text = self.search_input.clone();
            self.ctrl.set_search_text(text);
            self.clear_selection();
        }
    }

    pub fn handle_dialog_outcomes(&mut self) {
        while let Some(outcome) = self.dialogs.poll() {
            match outcome {
                DialogOutcome::Cancelled => {}
                DialogOutcome::Picked(purpose, path) => self.apply_dialog(purpose, path),
                DialogOutcome::Unavailable(purpose, start) => {
                    self.modal = Some(Modal::PathInput {
                        purpose,
                        value: start.to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }

    pub fn apply_dialog(&mut self, purpose: DialogPurpose, path: PathBuf) {
        match purpose {
            DialogPurpose::DriveCredentials => self.drive.connect_file(path),
            DialogPurpose::DriveSource => self.drive.add_sources(vec![path]),
            DialogPurpose::DriveRestore(remote, item) => self.drive.restore(remote, item, path),
            DialogPurpose::CopyAsRootTo(paths) => self.import_paths(paths, path, true),
            DialogPurpose::CopyTo(paths) => self.import_paths(paths, path, false),
            DialogPurpose::MoveTo(paths) => self.transfer(paths, path, Transfer::Move, false),
            DialogPurpose::MoveAsRootTo(paths) => self.transfer(paths, path, Transfer::Move, true),
            DialogPurpose::ExportTree(dir) => self.ctrl.export_directory_tree_async(dir, path),
            DialogPurpose::ExportResults { include_lines } => {
                let items: Vec<ExplorerItem> = self
                    .ctrl
                    .state
                    .visible
                    .iter()
                    .filter_map(|&i| self.ctrl.state.all_items.get(i).cloned())
                    .collect();
                match crate::app::search_service::export_search_results(&path, &items, include_lines)
                {
                    Ok(()) => self.toast(
                        tf!("Resultados exportados para {}", "Results exported to {}", path.display()),
                        ToastKind::Success,
                    ),
                    Err(err) => self.toast(tf!("Falha ao exportar: {err}", "Export failed: {err}"), ToastKind::Error),
                }
            }
        }
    }

    // ───────────────────────────── eventos de segundo plano ─────────────────────────────

    /// Mostra o painel de operações por causa de uma operação que começou. Se ele estava
    /// fechado, fecha sozinho quando as operações terminarem sem erro.
    pub fn show_ops_panel(&mut self) {
        if !self.ops_open {
            self.ops_open = true;
            self.ops_auto_close = Some(self.failed_operation_count());
        }
    }

    fn failed_operation_count(&self) -> usize {
        self.ctrl.state.operations.iter().filter(|t| t.error_count > 0).count()
    }

    /// Fecha o painel aberto por `show_ops_panel` quando não há mais operação em andamento.
    /// Se alguma terminou com erro, o painel fica aberto para o erro ser visto.
    fn auto_close_ops_panel(&mut self) {
        let Some(failed_before) = self.ops_auto_close else { return };
        if self.ctrl.state.has_running_operations() {
            return;
        }
        self.ops_auto_close = None;
        if self.failed_operation_count() <= failed_before {
            self.ops_open = false;
        }
    }

    fn pump_events(&mut self, ctx: &egui::Context) {
        let (_, out) = self.ctrl.poll_events();
        self.auto_close_ops_panel();
        if self.ctrl.state.load_version != self.seen_load_version && !self.ctrl.state.is_loading {
            self.seen_load_version = self.ctrl.state.load_version;
        }
        if out.directory_loaded {
            self.preview = None;
            // A árvore reflete pastas novas/removidas da pasta recarregada.
            let cur = self.ctrl.state.current_path.clone();
            if self.tree_children.remove(&cur).is_some() && self.tree_expanded.contains(&cur) {
                self.tree_request(&cur);
            }
            // A lista mudou: índices antigos deixam de valer. Re-seleciona por caminho quando pedido.
            self.selected.clear();
            self.rename = None;
            if !self.reselect.is_empty() {
                let wanted: std::collections::HashSet<PathBuf> = std::mem::take(&mut self.reselect).into_iter().collect();
                for (i, it) in self.ctrl.state.all_items.iter().enumerate() {
                    if wanted.contains(&it.full_path) {
                        self.selected.insert(i);
                    }
                }
                if let Some(&first) = self.selected.iter().next()
                    && let Some(row) = self.ctrl.state.visible.iter().position(|&v| v == first)
                {
                    self.cursor_row = Some(row);
                    self.anchor_row = Some(row);
                    self.scroll_to_row = Some(row);
                }
            }
            let n = self.ctrl.state.visible.len();
            if self.cursor_row.is_some_and(|r| r >= n) {
                self.cursor_row = None;
                self.anchor_row = None;
            }
        }
        if out.search_finished {
            self.results_open = true;
            if let Some(res) = &self.ctrl.state.last_search_result {
                let found = self.ctrl.state.all_items.len();
                let msg = tf!(
                    "Pesquisa concluída: {} resultado(s) em {}", "Search completed: {} result(s) in {}",
                    format_integer(found as u64),
                    crate::core::models::format_elapsed_precise(res.elapsed)
                );
                if res.truncated || res.cancelled || res.errors > 0 {
                    self.toast(self.ctrl.state.status.clone(), ToastKind::Info);
                } else {
                    self.toast(msg, ToastKind::Success);
                }
            }
        }
        for (id, children, _err) in out.tree_children_loaded {
            if let Some(path) = self.tree_pending.remove(&id) {
                let list: Vec<(String, PathBuf)> = children
                    .into_iter()
                    .filter_map(|c| c.path.map(|p| (c.name, p)))
                    .collect();
                // Limite de memória: árvores enormes guardam no máximo 4.000 nós lidos.
                if self.tree_children.len() > 4_000 {
                    let keep: std::collections::HashSet<PathBuf> = self.tree_expanded.clone();
                    self.tree_children.retain(|k, _| keep.contains(k));
                }
                self.tree_children.insert(path, std::sync::Arc::new(list));
            }
        }
        let submitted = if out.directory_loaded {
            self.submitted_address.take().filter(|(v,_)|*v==self.ctrl.state.load_version)
        } else {None};
        if let Some(msg) = out.load_failed.clone() {
            // Pasta sem permissão/removida: avisa e volta para onde estava (não fica "preso" nela).
            let failed = self.ctrl.state.current_path.clone();
            if self.ctrl.state.active_search_request.is_none() && self.ctrl.revert_failed_navigation() {
                self.after_navigation();
                self.reselect_after_nav(failed.clone());
                self.toast(format!("{} — {}", crate::core::models::folder_display_name(&failed), msg), ToastKind::Error);
            } else {
                self.toast(msg, ToastKind::Error);
            }
            if let Some((_, text)) = submitted {
                self.address_edit = Some(text);
                self.focus_address = true;
            }
        }
        if let Some((title, body)) = out.dialog_error {
            self.modal = Some(Modal::Message {
                title,
                body,
                error: true,
            });
        }
        for id in &out.operations_finished {
            self.undo_on_operation_finished(*id);
            if let Some(task) = self.ctrl.state.operations.iter().find(|t| t.id == *id) {
                let (kind, text) = if task.error_count > 0 {
                    (
                        ToastKind::Warning,
                        format!("{} — {}", task.summary, task.status_text),
                    )
                } else if task.status_text.starts_with("Cancel") {
                    (ToastKind::Info, tf!("{} — cancelada", "{} — canceled", task.summary))
                } else {
                    (ToastKind::Success, tf!("{} — concluída", "{} — completed", task.summary))
                };
                self.toast(text, kind);
            }
        }
        if out.reload_directory && !self.ctrl.state.is_searching && self.ctrl.state.active_search_request.is_none() {
            self.reload_keep_selection();
        }
        if let Some(path) = out.navigate_to {
            self.navigate(path);
        }
        if (out.should_close_window || self.ctrl.state.close_after_cancel)
            && !self.ctrl.state.has_running_operations() && !self.drive.busy() {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Estado inicial dos grupos do painel esquerdo, conforme Preferências → "Ao abrir o app".
    pub fn apply_sidebar_start_state(&mut self) {
        let closed = self.ctrl.state.settings.start_closed.clone();
        let is_closed = |k: &str| closed.iter().any(|c| c == k);
        self.ctrl.state.settings.collapsed_sections = ["arvore", "favoritos", "unidades", "rede"]
            .iter()
            .filter(|k| is_closed(k))
            .map(|k| k.to_string())
            .collect();
        self.tree_expanded.clear();
        let home = crate::platform::paths::home_dir();
        if !is_closed("sistema") {
            let root = crate::platform::paths::fallback_root();
            self.tree_expanded.insert(root.clone());
            self.tree_request(&root);
        }
        if !is_closed("inicio") {
            // Início aberto: já mostra o caminho até a pasta atual.
            let cur = self.ctrl.state.current_path.clone();
            if cur.starts_with(&home) {
                self.reveal_in_tree(&cur);
            } else {
                self.tree_expanded.insert(home.clone());
                self.tree_request(&home);
            }
        }
    }

    /// Guarda as abas abertas e a aba ativa para reabrir na próxima sessão.
    pub fn remember_session(&mut self) {
        if std::env::var_os("GT_SCREENSHOT").is_some() {
            return;
        }
        let st = &mut self.ctrl.state;
        st.sync_active_tab_from_state();
        st.settings.last_tabs = st
            .tabs
            .iter()
            .map(|t| t.current_path.to_string_lossy().into_owned())
            .collect();
        st.settings.last_active_tab = st.active_tab_index;
    }

    fn track_geometry(&mut self, ctx: &egui::Context) {
        self.track_geometry_ex(ctx, false);
    }

    fn track_geometry_ex(&mut self, ctx: &egui::Context, force: bool) {
        if !force && self.last_geometry_save.elapsed() < Duration::from_millis(300) {
            return;
        }
        self.last_geometry_save = Instant::now();
        self.remember_session();
        let info = ctx.input(|i| i.viewport().clone());
        let s = &mut self.ctrl.state.settings;
        if let Some(max) = info.maximized {
            s.window_maximized = max;
        }
        if !s.window_maximized {
            // No Wayland o `inner_rect` não vem preenchido; a área de conteúdo da janela principal
            // tem o mesmo tamanho (a barra de título é do sistema).
            let size = info.inner_rect.map_or_else(|| ctx.content_rect().size(), |r| r.size());
            if let Some((w, h)) = window_size_to_save(size, info.fullscreen.unwrap_or(false)) {
                s.window_width = w;
                s.window_height = h;
            }
            if let Some(r) = info.outer_rect {
                // O KWin põe a janela abaixo da barra de título: mede essa diferença uma vez
                // (posição pedida × posição real) e a desconta ao salvar, para não "descer" a cada abertura.
                if self.pos_delta.is_none() {
                    self.pos_delta = Some(match self.requested_pos {
                        Some((x, y)) => (r.min.x - x, r.min.y - y),
                        None => (0.0, 0.0),
                    });
                }
                let (dx, dy) = self.pos_delta.unwrap_or((0.0, 0.0));
                let s = &mut self.ctrl.state.settings;
                s.window_x = Some((r.min.x - dx).round() as i32);
                s.window_y = Some((r.min.y - dy).round() as i32);
            }
        }
        if std::env::var_os("GT_DEBUG_GEOM").is_some() {
            let st = &self.ctrl.state.settings;
            eprintln!(
                "geom inner={:?} outer={:?} conteudo={:?} max={:?} salvar=({:?},{:?}) tamanho={}x{}",
                info.inner_rect,
                info.outer_rect,
                ctx.content_rect().size(),
                info.maximized,
                st.window_x,
                st.window_y,
                st.window_width,
                st.window_height
            );
        }
    }

    // ───────────────────────────── atalhos de teclado ─────────────────────────────

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Com um diálogo aberto nenhum atalho age por trás dele (a pasta atual não muda sob o diálogo).
        if self.modal.is_some() || (self.ctrl.state.is_loading && !self.ctrl.state.all_items.is_empty()) {
            return;
        }
        if self.item_drag_active() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.cancel_item_drag();
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        let consume = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
            self.adv_search_open = true;
        }
        if consume(Modifiers::COMMAND, Key::Comma) {
            self.prefs = Some(PrefsDraft::from_settings(&self.ctrl.state.settings));
        }
        // Os demais atalhos são do explorador: em outra página agiriam numa pasta que não está na tela.
        if self.page != Page::Explorer {
            return;
        }
        if consume(Modifiers::COMMAND, Key::L) {
            self.address_edit = Some(self.ctrl.state.current_path.to_string_lossy().into_owned());
            self.focus_address = true;
        }
        if consume(Modifiers::COMMAND, Key::F) {
            self.focus_search = true;
        }
        if consume(Modifiers::COMMAND, Key::T) {
            let p = self.ctrl.state.current_path.clone();
            self.open_tab(p);
        }
        if consume(Modifiers::COMMAND, Key::W) && self.ctrl.state.tabs.len() > 1 {
            let idx = self.ctrl.state.active_tab_index;
            self.close_tab(idx);
        }
        let tab_modifier = if cfg!(target_os = "macos") { Modifiers::CTRL } else { Modifiers::COMMAND };
        if consume(tab_modifier | Modifiers::SHIFT, Key::Tab) {
            self.cycle_tab(-1);
        }
        if consume(tab_modifier, Key::Tab) {
            self.cycle_tab(1);
        }
        if consume(Modifiers::NONE, Key::F5) || (cfg!(target_os = "macos") && consume(Modifiers::COMMAND, Key::R)) {
            self.reload_keep_selection();
        }
        if consume(Modifiers::SHIFT, Key::F4) {
            self.open_terminal_here();
        }
        // Cmd+H e Cmd+Tab pertencem ao macOS.
        let show_hidden = if cfg!(target_os = "macos") {
            consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::Period)
        } else {
            consume(Modifiers::COMMAND, Key::H)
        };
        if show_hidden {
            let v = !self.ctrl.state.show_hidden;
            self.ctrl.set_show_hidden(v);
        }
        if consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::N) {
            self.modal = Some(Modal::new_folder());
        }
        if consume(Modifiers::ALT, Key::ArrowLeft) {
            self.nav_back();
        }
        if consume(Modifiers::ALT, Key::ArrowRight) {
            self.nav_forward();
        }
        if consume(Modifiers::ALT, Key::ArrowUp) || (cfg!(target_os = "macos") && !typing && consume(Modifiers::COMMAND, Key::ArrowUp)) {
            self.nav_up();
        }
        // Botões laterais do mouse (voltar/avançar).
        let (b1, b2) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if b1 {
            self.nav_back();
        }
        if b2 {
            self.nav_forward();
        }
        if consume(Modifiers::ALT, Key::Enter) || (cfg!(target_os = "macos") && !typing && consume(Modifiers::COMMAND, Key::I)) {
            let paths = self.selected_paths();
            self.open_properties(paths);
        }

        if typing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.address_edit = None;
        }
        if ctx.text_edit_focused() || self.rename.is_some() {
            return;
        }
        if ctx.input(|i| {
            i.events.iter().any(|event| {
                matches!(event,
                    egui::Event::Key { key: Key::C, modifiers, pressed: true, repeat: false, .. }
                        if modifiers.command && modifiers.shift && !modifiers.alt
                )
            })
        }) {
            let paths = self
                .nav_focus
                .clone()
                .map_or_else(|| self.selected_paths(), |p| vec![p]);
            self.copy_path_text(ctx, &paths);
            return;
        }

        // translate_clipboard_keys já separou os atalhos de texto dos de arquivos.
        let (ev_copy, ev_cut, ev_paste) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)),
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        let k_undo = consume(Modifiers::COMMAND, Key::Z);
        let nav = self.nav_focus.clone();
        if ev_copy {
            match nav.clone() {
                Some(p) => self.put_paths_on_clipboard(vec![p], false),
                None => self.copy_selection_to_clipboard(),
            }
        }
        if ev_cut {
            match nav.clone() {
                Some(p) => self.put_paths_on_clipboard(vec![p], true),
                None => self.cut_selection_to_clipboard(),
            }
        }
        if ev_paste {
            // Com foco no painel esquerdo, cola DENTRO da pasta focada.
            self.paste_into(nav.clone(), false);
        }
        if k_undo {
            self.undo_last();
        }
        if consume(Modifiers::COMMAND, Key::A) {
            self.select_all();
        }
        // Enter, setas e letras são do botão que está com o foco.
        if typing {
            return;
        }
        if consume(Modifiers::NONE, Key::Delete) {
            self.request_delete(false);
        }
        if consume(Modifiers::NONE, Key::F2) {
            self.begin_rename_selected();
        }
        if consume(Modifiers::NONE, Key::Backspace) {
            self.nav_up();
        }
        if consume(Modifiers::NONE, Key::Enter) {
            self.open_selected();
        }
        if consume(Modifiers::NONE, Key::Escape) {
            if self.ctrl.state.is_searching {
                self.ctrl.cancel_search();
            } else {
                self.clear_selection();
            }
        }
        // Busca por digitação: letras sem Ctrl/Alt posicionam no item que começa com elas.
        let typed: String = ctx.input(|i| {
            if i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command {
                return String::new();
            }
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        });
        if !typed.is_empty() && nav.is_none() {
            let st = &self.ctrl.state;
            let found = self.type_ahead.push(&typed, Instant::now(), st.visible.len(), self.cursor_row, |row| {
                st.all_items[st.visible[row]].name.as_str()
            });
            if let Some(row) = found {
                self.select_row(row, false, false);
                self.scroll_to_row = Some(row);
            }
            ctx.request_repaint_after(super::typeahead::RESET);
        }
        // Navegação por setas na lista.
        let n = self.ctrl.state.visible.len();
        if n > 0 {
            let shift = ctx.input(|i| i.modifiers.shift);
            let mut moved: Option<usize> = None;
            let cur = self.cursor_row.unwrap_or(0).min(n - 1);
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) {
                    moved = Some(if self.cursor_row.is_none() { 0 } else { (cur + 1).min(n - 1) });
                } else if i.key_pressed(Key::ArrowUp) {
                    moved = Some(cur.saturating_sub(1));
                } else if i.key_pressed(Key::PageDown) {
                    moved = Some((cur + 20).min(n - 1));
                } else if i.key_pressed(Key::PageUp) {
                    moved = Some(cur.saturating_sub(20));
                } else if i.key_pressed(Key::Home) {
                    moved = Some(0);
                } else if i.key_pressed(Key::End) {
                    moved = Some(n - 1);
                }
            });
            if let Some(row) = moved {
                self.select_row(row, shift, false);
                self.scroll_to_row = Some(row);
            }
        }
    }

    /// Seleção estilo explorador: clique simples, Ctrl (alternar) e Shift (intervalo).
    pub fn select_row(&mut self, row: usize, shift: bool, ctrl: bool) {
        self.preview = None;
        let Some(&idx) = self.ctrl.state.visible.get(row) else {
            return;
        };
        self.nav_focus = None;
        if shift {
            let anchor = self.anchor_row.unwrap_or(row);
            let (a, b) = if anchor <= row { (anchor, row) } else { (row, anchor) };
            if !ctrl {
                self.selected.clear();
            }
            for r in a..=b {
                if let Some(&i) = self.ctrl.state.visible.get(r) {
                    self.selected.insert(i);
                }
            }
        } else if ctrl {
            if !self.selected.remove(&idx) {
                self.selected.insert(idx);
            }
            self.anchor_row = Some(row);
        } else {
            self.selected.clear();
            self.selected.insert(idx);
            self.anchor_row = Some(row);
        }
        self.cursor_row = Some(row);
        if self.rename.as_ref().is_some_and(|(i, _, _)| *i != idx) {
            self.rename = None;
        }
    }

    // ───────────────────────────── abas ─────────────────────────────

    pub fn open_tab(&mut self, path: PathBuf) {
        self.ctrl.state.open_new_tab(path);
        self.ctrl.reload();
        self.after_navigation();
    }

    pub fn close_tab(&mut self, idx: usize) {
        if self.ctrl.state.close_tab(idx) {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if self.ctrl.state.switch_tab(idx) {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    fn cycle_tab(&mut self, delta: isize) {
        if self.ctrl.state.cycle_tab(delta) {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    // ───────────────────────────── barra superior ─────────────────────────────

    /// Linha 1 (Mica): ícone do app + abas, como a barra de título do Explorador do Windows 11.
    fn title_strip(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(9.0);
                ui.add(egui::Image::new((self.icon_tex.id(), Vec2::splat(20.0))));
            });
            ui.add_space(4.0);
            self.tab_strip(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.available_width() < 340.0 {
                    return;
                }
                ui.label(
                    RichText::new(format!("GT Files  v{} · {}", build_info::APP_VERSION, build_info::BUILD_DATE))
                        .size(11.5)
                        .color(p.text_tertiary),
                );
            });
        });
    }

    /// Linha 2 (camada): navegação + barra de endereço + pesquisa.
    fn address_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let st = &self.ctrl.state;
            let can_back = !st.back_stack.is_empty();
            let can_fwd = !st.forward_stack.is_empty();
            let can_up = st.current_path.parent().is_some();
            if fluent::enabled_if(ui, can_back, |ui| fluent::icon_button(ui, I::ARROW_LEFT, t!("Voltar (Alt+←)", "Back (Alt+←)"))).clicked() {
                self.nav_back();
            }
            if fluent::enabled_if(ui, can_fwd, |ui| fluent::icon_button(ui, I::ARROW_RIGHT, t!("Avançar (Alt+→)", "Forward (Alt+→)"))).clicked() {
                self.nav_forward();
            }
            if fluent::enabled_if(ui, can_up, |ui| fluent::icon_button(ui, I::ARROW_UP, t!("Pasta acima (Alt+↑)", "Up one folder (Alt+↑)"))).clicked() {
                self.nav_up();
            }
            if fluent::icon_button(ui, I::ARROW_CLOCKWISE, t!("Atualizar (F5)", "Refresh (F5)")).clicked() {
                self.reload_keep_selection();
            }
            ui.add_space(fluent::SP_XS);
            // Com espaço, o botão do terminal leva rótulo (um ícone sozinho passava despercebido).
            let term = if ui.available_width() >= TERMINAL_LABEL_MIN_W {
                fluent::tooltip(
                    fluent::button(ui, fluent::BtnKind::Standard, Some(I::TERMINAL_WINDOW), "Terminal"),
                    terminal_tip(),
                )
            } else {
                fluent::icon_button(ui, I::TERMINAL_WINDOW, terminal_tip())
            };
            if term.clicked() {
                self.open_terminal_here();
            }
            ui.add_space(8.0);
            // Retângulos explícitos: endereço ocupa o resto, pesquisa à direita (como no Windows 11).
            let full = ui.available_rect_before_wrap();
            // Janela estreita: a busca some e o endereço ocupa a linha toda.
            let search_w = if full.width() < 520.0 { 0.0 } else { (full.width() * 0.28).clamp(180.0, 340.0) };
            let addr_rect = Rect::from_min_max(full.min, Pos2::new(full.right() - search_w - 10.0, full.bottom()));
            let search_rect = Rect::from_min_max(Pos2::new(full.right() - search_w, full.top()), full.max);
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(addr_rect).layout(Layout::left_to_right(Align::Center)),
                |ui| self.address_bar(ui),
            );
            if search_w > 0.0 {
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(search_rect).layout(Layout::left_to_right(Align::Center)),
                    |ui| self.search_box(ui),
                );
            }
            ui.allocate_rect(full, Sense::hover());
        });
    }

    /// Desenha uma caixa de texto Fluent (TextBox): preenchimento de controle, traço sutil e
    /// a linha inferior de acento quando focada.
    fn fluent_textbox_frame(ui: &egui::Ui, rect: Rect, focused: bool) {
        let p = fluent::pal();
        let fill = if focused { p.control_input_active } else { p.control };
        ui.painter().rect(rect, fluent::cr(fluent::RADIUS_CONTROL), fill, Stroke::new(1.0, p.stroke_divider), StrokeKind::Inside);
        let line_h = if focused { 2.0 } else { 1.0 };
        let color = if focused { fluent::accent().fill } else { fluent::fade(p.text, if p.dark { 0.55 } else { 0.45 }) };
        let bottom = Rect::from_min_max(
            Pos2::new(rect.left() + 1.0, rect.bottom() - line_h),
            Pos2::new(rect.right() - 1.0, rect.bottom()),
        );
        ui.painter().rect_filled(
            bottom,
            CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 },
            color,
        );
    }

    fn address_bar(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let rect = ui.available_rect_before_wrap();
        let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 32.0));
        let rect = rect.translate(Vec2::new(0.0, (ui.available_height() - 32.0).max(0.0) / 2.0));
        Self::fluent_textbox_frame(ui, rect, self.address_edit.is_some());
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(8.0, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        if let Some(mut text) = self.address_edit.take() {
            child.label(RichText::new(I::FOLDER_OPEN).font(fluent::icon_font(15.0)).color(fluent::accent().fill));
            let resp = child.add(
                egui::TextEdit::singleline(&mut text)
                    .frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY)
                    .hint_text(if cfg!(target_os = "macos") { t!("Caminho, ~/pasta, smb://servidor/pasta", "Path, ~/folder, smb://server/folder") } else { t!("Caminho, ~/pasta, smb://servidor/pasta, sftp://…", "Path, ~/folder, smb://server/folder, sftp://…") }),
            );
            if self.focus_address {
                use egui::text::{CCursor, CCursorRange};
                resp.request_focus();
                let mut state = egui::TextEdit::load_state(child.ctx(), resp.id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(text.chars().count()),
                )));
                egui::TextEdit::store_state(child.ctx(), resp.id, state);
                child.ctx().request_repaint();
                self.focus_address = false;
            }
            let enter = resp.lost_focus() && child.input(|i| i.key_pressed(Key::Enter));
            let esc = child.input(|i| i.key_pressed(Key::Escape));
            if enter {
                if let Some(req) = self.ctrl.navigate_address(&text) {
                    self.network = Some(NetworkForm::from_request(&req));
                    self.address_edit = None;
                } else if !text.trim().is_empty() {
                    self.submitted_address = Some((self.ctrl.state.load_version,text));
                    self.after_navigation();
                }
            } else if esc || resp.lost_focus() {
                // fecha edição
            } else {
                self.address_edit = Some(text);
            }
            return;
        }

        // Migalhas de pão clicáveis.
        let crumbs = build_breadcrumbs(&self.ctrl.state.current_path);
        let mut nav: Option<PathBuf> = None;
        let mut new_tab: Option<PathBuf> = None;
        child.spacing_mut().item_spacing.x = 2.0;
        let icon = if self.ctrl.state.current_path == crate::platform::paths::home_dir() {
            I::HOUSE
        } else {
            I::FOLDER_OPEN
        };
        child.label(RichText::new(icon).font(fluent::icon_font(15.0)).color(fluent::accent().fill));
        // Mostra só os últimos segmentos que cabem.
        let max_crumbs = ((rect.width() / 110.0) as usize).max(2);
        let skip = crumbs.len().saturating_sub(max_crumbs);
        if skip > 0 {
            child.label(RichText::new("…").color(p.text_tertiary));
        }
        let last = crumbs.len().saturating_sub(1);
        for (i, c) in crumbs.iter().enumerate().skip(skip) {
            if i > skip || skip > 0 {
                child.label(RichText::new(I::CARET_RIGHT).font(fluent::icon_font(11.0)).color(p.text_tertiary));
            }
            let is_last = i == last;
            let label = RichText::new(&c.name)
                .size(13.0)
                .color(if is_last { p.text } else { p.text_secondary });
            let r = child.add(
                egui::Button::new(if is_last { label.strong() } else { label })
                    .frame(false)
                    .min_size(Vec2::new(0.0, 22.0)),
            );
            if r.clicked() {
                if is_last {
                    self.address_edit = Some(self.ctrl.state.current_path.to_string_lossy().into_owned());
                    self.focus_address = true;
                } else {
                    nav = Some(c.path.clone());
                }
            }
            self.drop_target(&child, r.rect, &c.path);
            fluent::context_menu(&r, |ui| {
                if fluent::menu_item(ui, Some(I::PLUS), t!("Abrir em nova aba", "Open in new tab"), "").clicked() {
                    new_tab = Some(c.path.clone());
                    ui.close();
                }
                if fluent::menu_item(ui, Some(I::COPY), t!("Copiar caminho", "Copy path"), "").clicked() {
                    ui.ctx().copy_text(c.path.to_string_lossy().into_owned());
                    ui.close();
                }
                fluent::divider(ui);
                self.terminal_menu_items(ui, &c.path, "");
            });
        }
        // Clique no espaço vazio entra no modo de edição.
        let rest = child.available_rect_before_wrap();
        let resp = child.allocate_rect(rest, Sense::click());
        if resp.clicked() {
            self.address_edit = Some(self.ctrl.state.current_path.to_string_lossy().into_owned());
            self.focus_address = true;
        }
        // Botão direito no espaço vazio da barra: ações sobre a pasta atual.
        let current = self.ctrl.state.current_path.clone();
        let mut edit = false;
        fluent::context_menu(&resp, |ui| {
            self.terminal_menu_items(ui, &current, "Shift+F4");
            fluent::divider(ui);
            if fluent::menu_item(ui, None, t!("Copiar caminho", "Copy path"), "").clicked() {
                ui.ctx().copy_text(current.to_string_lossy().into_owned());
                ui.close();
            }
            if fluent::menu_item(ui, None, t!("Editar endereço", "Edit address"), shortcut!("L")).clicked() {
                edit = true;
                ui.close();
            }
        });
        if edit {
            self.address_edit = Some(current.to_string_lossy().into_owned());
            self.focus_address = true;
        }
        resp.on_hover_text(shortcut!("Clique para digitar um endereço", "Click to type an address", "L"));
        if let Some(path) = nav {
            self.navigate(path);
        }
        if let Some(path) = new_tab {
            self.open_tab(path);
        }
    }

    fn search_box(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
        let focused = ui.memory(|m| m.focused() == Some(egui::Id::unique("gt-search")));
        Self::fluent_textbox_frame(ui, rect, focused);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(8.0, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.label(RichText::new(I::MAGNIFYING_GLASS).font(fluent::icon_font(15.0)).color(p.text_tertiary));
        let busy = self.ctrl.state.is_searching || (self.ctrl.state.is_loading && !self.search_input.is_empty());
        let clear_w = if self.search_input.is_empty() { 0.0 } else { 22.0 };
        let resp = child.add(
            egui::TextEdit::singleline(&mut self.search_input)
                .id(egui::Id::unique("gt-search"))
                .frame(egui::Frame::NONE)
                .desired_width(child.available_width() - clear_w)
                .hint_text(if self.ctrl.state.settings.search_subfolders {
                    t!("Buscar nesta pasta e subpastas", "Search this folder and subfolders")
                } else {
                    t!("Filtrar nesta pasta", "Filter this folder")
                }),
        );
        if self.focus_search {
            resp.request_focus();
            self.focus_search = false;
        }
        if resp.changed() {
            self.search_debounce = Some(Instant::now());
        }
        if resp.lost_focus() && child.input(|i| i.key_pressed(Key::Enter)) {
            self.search_debounce = None;
            self.apply_search_input();
        }
        if !self.search_input.is_empty() {
            let icon = if busy { I::CIRCLE_NOTCH } else { I::X };
            if icon_button_small(&mut child, icon, t!("Limpar pesquisa", "Clear search")).clicked() {
                self.search_input.clear();
                self.ctrl.clear_search();
                self.clear_selection();
            }
        }
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let tabs: Vec<(usize, String)> = self
            .ctrl
            .state
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let path = if i == self.ctrl.state.active_tab_index {
                    &self.ctrl.state.current_path
                } else {
                    &t.current_path
                };
                (i, crate::core::models::folder_display_name(path))
            })
            .collect();
        let active = self.ctrl.state.active_tab_index;
        let mut switch: Option<usize> = None;
        let mut close: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let n_tabs = tabs.len();
            for (pos, (i, name)) in tabs.iter().enumerate() {
                let is_active = *i == active;
                let galley = ui.painter().layout_no_wrap(
                    name.clone(),
                    egui::FontId::proportional(12.5),
                    p.text,
                );
                let w = (galley.size().x + 70.0).clamp(140.0, 240.0);
                let (slot, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
                // Abas do Windows 11: encostadas embaixo, cantos superiores de 8 px; a ativa tem a
                // cor da barra de endereço e "orelhas" côncavas que a fundem com ela.
                let rect = Rect::from_min_max(Pos2::new(slot.left(), slot.top() + 8.0), slot.right_bottom());
                if is_active {
                    let painter = ui.painter();
                    painter.rect_filled(rect, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, p.layer);
                    for (corner_x, sign) in [(rect.left(), -1.0f32), (rect.right(), 1.0f32)] {
                        let ear = Rect::from_min_max(
                            Pos2::new(corner_x.min(corner_x + sign * 8.0), rect.bottom() - 8.0),
                            Pos2::new(corner_x.max(corner_x + sign * 8.0), rect.bottom()),
                        );
                        painter.rect_filled(ear, 0.0, p.layer);
                        painter.circle_filled(Pos2::new(corner_x + sign * 8.0, rect.bottom() - 8.0), 8.0, p.bg_base);
                    }
                } else if resp.hovered() {
                    ui.painter().rect_filled(
                        rect.shrink2(Vec2::new(2.0, 4.0)),
                        fluent::cr(fluent::RADIUS_OVERLAY),
                        p.subtle,
                    );
                } else if pos + 1 < n_tabs && tabs.get(pos + 1).is_none_or(|(j, _)| *j != active) {
                    // Separador entre abas inativas.
                    ui.painter().vline(
                        rect.right(),
                        (rect.top() + 10.0)..=(rect.bottom() - 10.0),
                        Stroke::new(1.0, p.stroke_divider),
                    );
                }
                ui.painter().text(
                    rect.left_center() + Vec2::new(18.0, 0.0),
                    Align2::CENTER_CENTER,
                    I::FOLDER,
                    fluent::icon_fill_font(15.0),
                    fluent::kind_color(crate::core::models::IconKind::Folder),
                );
                let text_rect = Rect::from_min_max(
                    rect.left_top() + Vec2::new(34.0, 0.0),
                    rect.right_bottom() - Vec2::new(30.0, 0.0),
                );
                ui.painter().with_clip_rect(text_rect).galley(
                    Pos2::new(text_rect.left(), rect.center().y - galley.size().y / 2.0),
                    galley,
                    p.text,
                );
                if tabs.len() > 1 {
                    let x_rect = Rect::from_center_size(rect.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(20.0));
                    let x_resp = ui.interact(x_rect, ui.scope_id().with(("tab-x", i)), Sense::click());
                    if x_resp.hovered() {
                        ui.painter().rect_filled(x_rect, fluent::cr(fluent::RADIUS_CONTROL), p.subtle);
                    }
                    if resp.hovered() || is_active || x_resp.hovered() {
                        ui.painter().text(x_rect.center(), Align2::CENTER_CENTER, I::X, fluent::icon_font(11.0), p.text_tertiary);
                    }
                    if x_resp.clicked() {
                        close = Some(*i);
                    }
                }
                if resp.middle_clicked() {
                    close = Some(*i);
                } else if resp.clicked() {
                    switch = Some(*i);
                }
            }
            ui.vertical(|ui| {
                ui.add_space(12.0);
                if fluent::icon_button_small(ui, I::PLUS, shortcut!("Nova aba", "New tab", "T"), 28.0).clicked() {
                    let path = self.ctrl.state.current_path.clone();
                    self.open_tab(path);
                }
            });
        });
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = switch {
            self.switch_tab(i);
        }
    }

    // ───────────────────────────── barra de ferramentas da lista ─────────────────────────────

    /// Linha 3 (camada): barra de comandos no estilo do Explorador do Windows 11.
    fn list_toolbar(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let compact = ui.available_width() < 1100.0;
        // Janela estreita: os grupos da barra quebram em linhas (horizontal_wrapped).
        let narrow = ui.available_width() < NARROW_W;
        let layout = if narrow { Layout::left_to_right(Align::Center).with_main_wrap(true) } else { Layout::left_to_right(Align::Center) };
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let has_sel = !self.selected.is_empty();
            let new_folder = if compact {
                fluent::icon_button(ui, I::FOLDER_PLUS, shortcut!("Nova pasta", "New folder", "Shift+N"))
            } else {
                fluent::button(ui, fluent::BtnKind::Subtle, Some(I::FOLDER_PLUS), t!("Nova pasta", "New folder"))
            };
            if new_folder.clicked() {
                self.modal = Some(Modal::new_folder());
            }
            fluent::command_separator(ui);
            // Grupo da área de transferência só com ícones, como no Windows 11.
            if fluent::enabled_if(ui, has_sel, |ui| fluent::icon_button(ui, I::SCISSORS, shortcut!("Recortar", "Cut", "X"))).clicked() {
                self.cut_selection_to_clipboard();
            }
            if fluent::enabled_if(ui, has_sel, |ui| fluent::icon_button(ui, I::COPY, shortcut!("Copiar", "Copy", "C"))).clicked() {
                self.copy_selection_to_clipboard();
            }
            if fluent::icon_button(ui, I::CLIPBOARD, shortcut!("Colar", "Paste", "V")).clicked() {
                self.paste(false);
            }
            if fluent::enabled_if(ui, self.selected.len() == 1, |ui| fluent::icon_button(ui, I::PENCIL_SIMPLE, t!("Renomear (F2)", "Rename (F2)"))).clicked() {
                self.begin_rename_selected();
            }
            if fluent::enabled_if(ui, has_sel, |ui| fluent::icon_button(ui, I::TRASH, t!("Excluir (Delete)", "Delete (Delete)"))).clicked() {
                self.request_delete(false);
            }
            fluent::command_separator(ui);
            let tb = |ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool| -> egui::Response {
                if compact {
                    fluent::enabled_if(ui, enabled, |ui| fluent::icon_button(ui, icon, label))
                } else {
                    fluent::enabled_if(ui, enabled, |ui| fluent::button(ui, fluent::BtnKind::Subtle, Some(icon), label))
                }
            };
            if tb(ui, I::ARCHIVE, t!("Compactar", "Compress"), has_sel).clicked() {
                let paths = self.selected_paths();
                self.modal = Some(Modal::compress(paths));
            }
            if tb(ui, I::INFO, t!("Propriedades", "Properties"), true).clicked() {
                let paths = self.selected_paths();
                self.open_properties(paths);
            }

            if narrow {
                fluent::command_separator(ui);
                self.command_bar_right(ui, p, compact);
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.command_bar_right(ui, p, compact));
            }
        });
    }

    /// Lado direito da barra de comandos (exibição, pesquisa, operações, configurações).
    fn command_bar_right(&mut self, ui: &mut egui::Ui, p: &fluent::Palette, compact: bool) {
                ui.spacing_mut().item_spacing.x = 2.0;
                if fluent::icon_button(ui, I::GEAR_SIX, shortcut!("Preferências", "Settings", ",")).clicked() {
                    self.prefs = Some(PrefsDraft::from_settings(&self.ctrl.state.settings));
                }
                let running = self.ctrl.state.active_operation_count();
                let ops_resp = fluent::icon_toggle(ui, I::STACK, t!("Operações em andamento", "Operations in progress"), self.ops_open);
                if running > 0 {
                    let c = ops_resp.rect.right_top() + Vec2::new(-5.0, 5.0);
                    ui.painter().circle_filled(c, 7.0, fluent::accent().fill);
                    ui.painter().text(c, Align2::CENTER_CENTER, running.to_string(), egui::FontId::proportional(9.5), fluent::accent().on_accent);
                }
                if ops_resp.clicked() {
                    self.ops_open = !self.ops_open;
                    self.ops_auto_close = None;
                }
                let details = if compact {
                    fluent::icon_toggle(ui, I::SIDEBAR_SIMPLE, t!("Painel de detalhes", "Details pane"), self.show_details)
                } else {
                    let r = fluent::button(ui, fluent::BtnKind::Subtle, Some(I::SIDEBAR_SIMPLE), t!("Detalhes", "Details"));
                    if self.show_details {
                        ui.painter().rect_filled(r.rect, fluent::cr(fluent::RADIUS_CONTROL), p.subtle);
                    }
                    r
                };
                if details.clicked() {
                    self.show_details = !self.show_details;
                }
                fluent::command_separator(ui);
                let hidden = self.ctrl.state.show_hidden;
                if fluent::icon_toggle(ui, if hidden { I::EYE } else { I::EYE_SLASH }, if cfg!(target_os = "macos") { shortcut!("Mostrar ocultos", "Show hidden files", "Shift+.") } else { shortcut!("Mostrar ocultos", "Show hidden files", "H") }, hidden).clicked() {
                    self.ctrl.set_show_hidden(!hidden);
                }
                let sub = self.ctrl.state.settings.search_subfolders;
                if fluent::icon_toggle(ui, I::TREE_STRUCTURE, t!("Pesquisar também nas subpastas", "Also search in subfolders"), sub).clicked() {
                    self.ctrl.set_search_subfolders(!sub);
                    self.ctrl.state.save_settings();
                }
                if fluent::icon_button(ui, I::FUNNEL, shortcut!("Pesquisa avançada", "Advanced search", "Shift+F")).clicked() {
                    self.adv_search_open = !self.adv_search_open;
                }
                let (loading, searching, adv) = {
                    let st = &self.ctrl.state;
                    (st.is_loading, st.is_searching, st.active_search_request.is_some())
                };
                if loading || searching {
                    ui.add_space(4.0);
                    ui.add(egui::Spinner::new().size(15.0).color(fluent::accent().fill));
                    if searching && fluent::button(ui, fluent::BtnKind::Standard, Some(I::STOP), t!("Parar", "Stop")).clicked() {
                        self.ctrl.cancel_search();
                    }
                }
                if adv {
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::X), t!("Sair da pesquisa", "Exit search")).clicked() {
                        self.search_input.clear();
                        self.ctrl.clear_search();
                        self.clear_selection();
                    }
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::ROWS), t!("Resultados", "Results")).clicked() {
                        self.results_open = true;
                    }
                }
    }

    // ───────────────────────────── barra de status ─────────────────────────────

    fn status_bar(&self, ui: &mut egui::Ui, bytes: u64) {
        let p = fluent::pal();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let st = &self.ctrl.state;
            let status_color = if ["Falha", "Não foi", "Fail", "Could not"].iter().any(|mark| st.status.contains(mark)) {
                p.critical
            } else {
                p.text_secondary
            };
            ui.label(RichText::new(I::LIGHTNING).font(fluent::icon_font(13.0)).color(fluent::accent().fill));
            let counts = (st.status.ends_with(" arquivos") && st.status.contains(" pastas · "))
                || (st.status.ends_with(" files") && st.status.contains(" folders · "));
            let shown = if !st.is_loading && counts {
                t!("Pronto", "Ready").to_string()
            } else {
                st.status.clone()
            };
            let wide = ui.available_width() > NARROW_W;
            if wide {
                ui.add(egui::Label::new(RichText::new(shown).size(12.0).color(status_color)).truncate());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if wide {
                ui.label(
                    RichText::new(tf!(
                        "{} threads · E/S {}", "{} threads · I/O {}",
                        self.threads,
                        self.io_threads
                    ))
                    .size(11.5)
                    .color(p.text_tertiary),
                )
                .on_hover_text(tf!(
                    "{} threads lógicas detectadas. Varreduras paralelas usam até {} requisições simultâneas \
                     (fila profunda para NVMe PCIe 4.0/5.0).\nCópia: {} scanners / {} workers · Exclusão: {} / {}", "{} logical threads detected. Parallel scans use up to {} simultaneous requests (deep queue for NVMe PCIe 4.0/5.0).\nCopy: {} scanners / {} workers · Delete: {} / {}",
                    self.threads,
                    self.io_threads,
                    st.settings.copy_scanners,
                    st.settings.copy_workers,
                    st.settings.delete_scanners,
                    st.settings.delete_workers
                ));
                if let Some(el) = st.last_load_elapsed {
                    ui.label(
                        RichText::new(format!("{:.1} ms", el.as_secs_f64() * 1000.0))
                            .size(11.5)
                            .color(p.text_tertiary),
                    )
                    .on_hover_text(t!("Tempo da última listagem/pesquisa", "Time of the last listing/search"));
                }
                }
                let sel = self.selected.len();
                if sel > 0 {
                    let txt = if bytes > 0 {
                        tf!("{} selecionado(s) · {}", "{} selected · {}", format_integer(sel as u64), format_size(bytes))
                    } else {
                        tf!("{} selecionado(s)", "{} selected", format_integer(sel as u64))
                    };
                    ui.label(
                        RichText::new(txt)
                        .size(11.5)
                        .color(fluent::accent().fill),
                    );
                }
                ui.label(
                    RichText::new(tf!(
                        "{} pastas · {} arquivos · {}", "{} folders · {} files · {}",
                        format_integer(st.dir_count as u64),
                        format_integer(st.file_count as u64),
                        format_size(st.visible_bytes)
                    ))
                    .size(11.5)
                    .color(p.text_secondary),
                );
            });
        });
    }

    // ───────────────────────────── painel de detalhes ─────────────────────────────

    fn details_panel(&mut self, ui: &mut egui::Ui, dirs: usize, bytes: u64) {
        let p = fluent::pal();
        let count = self.selected.len();
        let mut open = false;
        let mut properties = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            if count == 1 && let Some(it) = self.selected.first().and_then(|&i| self.ctrl.state.all_items.get(i)) {
                let (icon, color) = fluent::item_icon(it);
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, icon, color, 72.0);
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(&it.name).font(fluent::semibold_font(15.0)).color(p.text)).wrap());
                    ui.label(RichText::new(it.type_label()).size(12.0).color(p.text_tertiary));
                });
                ui.add_space(12.0);
                fluent::divider(ui);
                ui.add_space(8.0);
                if !it.is_directory {
                    fluent::kv_row(ui, t!("Tamanho", "Size"), &format!("{} ({} bytes)", format_size(it.size), format_integer(it.size)));
                }
                fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
                fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
                if it.accessed.is_some() {
                    fluent::kv_row(ui, t!("Acessado", "Accessed"), &crate::core::models::format_datetime_full(it.accessed));
                }
                fluent::kv_row(ui, t!("Local", "Location"), &it.location());
                if it.is_symlink
                    && let Ok(t) = std::fs::read_link(&it.full_path)
                {
                    fluent::kv_row(ui, t!("Aponta para", "Points to"), &t.to_string_lossy());
                }
                if let Some(cm) = &it.content_matches {
                    fluent::kv_row(ui, t!("Ocorrências", "Matches"), &tf!("{} linha(s)", "{} line(s)", format_integer(cm.matching_lines)));
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(if it.is_directory { I::FOLDER_OPEN } else { I::ARROW_SQUARE_OUT }), t!("Abrir", "Open")).clicked() {
                        open = true;
                    }
                    if fluent::button(ui, fluent::BtnKind::Standard, Some(I::INFO), t!("Propriedades", "Properties")).clicked() {
                        properties = true;
                    }
                });
                // Prévia de texto para arquivos pequenos.
                if !it.is_directory && it.size > 0 && it.size <= 256 * 1024 && is_text_like(&it.extension) {
                    ui.add_space(10.0);
                    ui.label(fluent::body_strong(t!("Prévia", "Preview")));
                    let version = self.ctrl.state.load_version;
                    if self.preview.as_ref().is_none_or(|(v, path, _)| *v != version || path != &it.full_path) {
                        self.preview = Some((version, it.full_path.clone(), read_preview(&it.full_path)));
                    }
                    let preview = &self.preview.as_ref().unwrap().2;
                    egui::Frame::NONE
                        .fill(p.control_input_active)
                        .stroke(Stroke::new(1.0, p.stroke_divider))
                        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(preview).monospace().size(11.0).color(p.text_secondary)).wrap());
                        });
                }
            } else if count > 1 {
                let files = count.saturating_sub(dirs);
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, I::STACK, fluent::accent().fill, 72.0);
                    ui.add_space(8.0);
                    ui.label(RichText::new(tf!("{} itens selecionados", "{} items selected", format_integer(count as u64))).font(fluent::semibold_font(15.0)));
                });
                ui.add_space(12.0);
                fluent::kv_row(ui, t!("Pastas", "Folders"), &format_integer(dirs as u64));
                fluent::kv_row(ui, t!("Arquivos", "Files"), &format_integer(files as u64));
                fluent::kv_row(ui, t!("Tamanho", "Size"), &tf!("{} (sem subpastas)", "{} (without subfolders)", format_size(bytes)));
                ui.add_space(10.0);
                if fluent::button(ui, fluent::BtnKind::Standard, Some(I::INFO), t!("Calcular total (Propriedades)", "Calculate total (Properties)")).clicked() {
                    properties = true;
                }
            } else {
                let st = &self.ctrl.state;
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    fluent::icon_badge(ui, I::FOLDER_OPEN, fluent::kind_color(crate::core::models::IconKind::Folder), 72.0);
                    ui.add_space(8.0);
                    ui.label(RichText::new(crate::core::models::folder_display_name(&st.current_path)).font(fluent::semibold_font(15.0)));
                    ui.label(RichText::new(t!("Pasta atual", "Current folder")).size(12.0).color(p.text_tertiary));
                });
                ui.add_space(12.0);
                fluent::kv_row(ui, t!("Caminho", "Path"), &st.current_path.to_string_lossy());
                fluent::kv_row(ui, t!("Pastas", "Folders"), &format_integer(st.dir_count as u64));
                fluent::kv_row(ui, t!("Arquivos", "Files"), &format_integer(st.file_count as u64));
                fluent::kv_row(ui, t!("Tamanho", "Size"), &tf!("{} (nível atual)", "{} (current level)", format_size(st.visible_bytes)));
                ui.add_space(10.0);
                ui.label(RichText::new(t!("Selecione um item para ver detalhes. Alt+Enter abre Propriedades com o cálculo completo em paralelo.", "Select an item to see its details. Alt+Enter opens Properties with the full parallel calculation.")).size(11.5).color(p.text_tertiary));
            }
            ui.add_space(16.0);
            fluent::divider(ui);
            ui.add_space(6.0);
            ui.label(RichText::new(format!("GT Files {}", build_info::version_line())).size(10.5).color(p.text_tertiary));
        });
        if open {
            self.open_selected();
        } else if properties {
            self.open_properties(self.selected_paths());
        }
    }

    fn paint_toasts(&mut self, ctx: &egui::Context) {
        let p = fluent::pal();
        let now = Instant::now();
        self.toasts.retain(|t| now.duration_since(t.born) < Duration::from_millis(4200));
        if self.toasts.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 44.0;
        for (i, t) in self.toasts.iter().enumerate().rev() {
            let age = now.duration_since(t.born).as_secs_f32();
            let fade = if age > 3.6 { ((4.2 - age) / 0.6).clamp(0.0, 1.0) } else { (age / 0.15).clamp(0.0, 1.0) };
            let id = egui::Id::unique(("gt-toast", i, t.born));
            let area = egui::Area::new(id)
                .order(egui::Order::Tooltip)
                .fixed_pos(Pos2::new(screen.right() - 16.0, y))
                .pivot(Align2::RIGHT_BOTTOM)
                .interactable(false);
            let resp = area.show(ctx, |ui| {
                ui.set_opacity(fade);
                egui::Frame::NONE
                    .fill(p.bg_flyout)
                    .stroke(Stroke::new(1.0, p.stroke_flyout))
                    .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
                    .inner_margin(Margin::symmetric(12, 9))
                    .shadow(ctx.global_style().visuals.popup_shadow)
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t.icon).font(fluent::icon_font(16.0)).color(t.color));
                            ui.add(egui::Label::new(RichText::new(&t.text).size(12.5).color(p.text)).wrap());
                        });
                    });
            });
            y -= resp.response.rect.height() + 8.0;
        }
        ctx.request_repaint_after(Duration::from_millis(60));
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        let drive = self.page == Page::Drive;
        if !dropped.is_empty() {
            if drive {
                // Um arquivo de conexão nunca deve entrar na seleção de backup
                // quando o usuário o solta sobre o assistente do Google.
                if self.drive.busy() {
                    self.toast(t!("Aguarde a operação e solte os arquivos novamente.", "Wait for the operation to finish and drop the files again."), ToastKind::Info);
                } else {
                    self.drive.drop_files(dropped);
                }
            } else {
                let target = &self.ctrl.state.current_path;
                if !dropped.iter().all(|p| p.parent() == Some(target.as_path())) {
                    self.import_paths(dropped, target.clone(), false);
                }
            }
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let p = fluent::pal();
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("gt-drop")));
            let r = ctx.content_rect().shrink(10.0);
            painter.rect(r, fluent::cr(fluent::RADIUS_OVERLAY), fluent::fade(fluent::accent().fill, 0.10), Stroke::new(2.0, fluent::accent().fill), StrokeKind::Inside);
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                if drive && self.drive.busy() {
                    t!("Aguarde a operação terminar", "Wait for the operation to finish").to_string()
                } else if drive && self.drive.configuring() {
                    t!("Solte o JSON para conectar ao Google", "Drop the JSON file to connect to Google").to_string()
                } else if drive {
                    t!("Solte para adicionar ao backup", "Drop to add to backup").to_string()
                } else {
                    tf!("Solte para copiar para {}", "Drop to copy to {}", crate::core::models::folder_display_name(&self.ctrl.state.current_path))
                },
                egui::FontId::proportional(20.0),
                p.text,
            );
        }
    }
}

impl GtApp {
    /// Captura de tela automatizada para documentação/testes:
    /// `GT_SCREENSHOT=/tmp/x.png GT_SCENE=props|ops|search|prefs|about|light GTFiles [pasta]`.
    /// Teste de cópia reproduzível: `GT_SCENE=copy GT_COPY_SRC=<origem> GT_COPY_DST=<pasta destino>`
    /// copia pelo mesmo caminho do "Colar", imprime o tempo de parede e captura a tela ao terminar
    /// (`GT_SCENE=delete GT_DELETE=<pasta>` faz o mesmo com a exclusão definitiva).
    fn automation(&mut self, ctx: &egui::Context) {
        let Ok(out) = std::env::var("GT_SCREENSHOT") else { return };
        let scene = std::env::var("GT_SCENE").unwrap_or_default();
        if self.frame_no == 2 {
            // A captura de tela inclui só a janela principal.
            ctx.set_embed_viewports(true);
            if scene.contains("light") {
                super::apply_theme(ctx, crate::core::settings::ThemeMode::Light);
            } else {
                super::apply_theme(ctx, crate::core::settings::ThemeMode::Dark);
            }
        }
        if self.frame_no == 12 {
            if !self.ctrl.state.visible.is_empty() {
                let row = 1.min(self.ctrl.state.visible.len() - 1);
                self.select_row(row, false, false);
            }
            if scene.contains("cloud") { self.page = Page::Drive; }
            if scene.contains("props") || scene.contains("share") {
                self.open_properties(vec![self.ctrl.state.current_path.clone()]);
                if scene.contains("share") && let Some(w) = self.properties.last_mut() {
                    w.select_share_tab(scene.contains("sharestatus"));
                }
            }
            if scene.contains("search") {
                self.adv_search_open = true;
            }
            if scene.contains("prefs") {
                self.prefs = Some(PrefsDraft::from_settings(&self.ctrl.state.settings));
            }
            if scene.contains("cliptest") {
                self.cut_selection_to_clipboard();
            }
            if scene.contains("tree") {
                let c = self.ctrl.state.current_path.clone();
                self.reveal_in_tree(&c);
            }
            if scene.contains("drive") {
                // GT_VOL=nome escolhe a unidade (parte do nome); senão, a primeira montada.
                let want = std::env::var("GT_VOL").unwrap_or_default();
                let vols = self.ctrl.state.storage_volumes.clone();
                if let Some(v) = vols
                    .iter()
                    .find(|v| !want.is_empty() && v.display_name.contains(&want))
                    .or_else(|| vols.iter().find(|v| v.is_mounted()))
                {
                    self.open_volume_properties(v.clone());
                }
            }
            if scene.contains("places") {
                self.edit_places = true;
            }
            if scene.contains("about") {
                self.about_open = true;
            }
            if scene.contains("ops") && !scene.contains("props") {
                self.ops_open = true;
            }
            if scene.contains("terminal") {
                self.open_terminal_here();
            }
            // GT_SCENE=cargo + GT_CARGO=<chave de TERMINAL_MENU> executa o comando no terminal.
            if scene.contains("cargo")
                && let Ok(key) = std::env::var("GT_CARGO")
                && let Some((_, _, Some(cmd))) = crate::core::settings::TERMINAL_MENU.iter().find(|(k, _, _)| *k == key)
            {
                let dir = self.ctrl.state.current_path.clone();
                self.run_in_terminal_at(&dir, cmd);
            }
            if scene.contains("copy")
                && let (Ok(src), Ok(dst)) = (std::env::var("GT_COPY_SRC"), std::env::var("GT_COPY_DST"))
            {
                self.bench = Some((Instant::now(), None));
                self.import_paths(vec![PathBuf::from(src)], PathBuf::from(dst), false);
            }
            // GT_SCENE=delete + GT_DELETE=<pasta>: exclusão definitiva, a mesma do diálogo confirmado.
            if scene.contains("delete")
                && let Ok(path) = std::env::var("GT_DELETE")
            {
                self.bench = Some((Instant::now(), None));
                self.ctrl.start_delete(vec![PathBuf::from(path)]);
            }
            if scene.contains("toast") {
                self.toast(t!("Cópia concluída — 12.480 arquivos · 18,4 GB em 00:00:07.412", "Copy completed — 12,480 files · 18.4 GB in 00:00:07.412"), ToastKind::Success);
            }
        }
        // Durante uma medição a janela redesenha só como no uso normal (avisos de progresso e o
        // intervalo de quando há operação em curso), não sem parar: onde o desenho é feito pelo
        // processador (máquina sem placa de vídeo), isso tomaria núcleos da própria cópia.
        if !self.bench.as_ref().is_some_and(|(_, shot)| shot.is_none()) {
            ctx.request_repaint();
        }
        let mut wait = std::env::var("GT_SHOT_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(90u64);
        if let Some((t0, shot)) = &mut self.bench {
            // A captura espera a cópia terminar (mais alguns quadros para a lista recarregar).
            if shot.is_none()
                && let Some(task) = self.ctrl.state.operations.last().filter(|t| !t.is_running)
            {
                let (motor_ms, files, bytes) = task
                    .progress
                    .as_ref()
                    .map_or((0, 0, 0), |pr| (pr.elapsed.as_millis(), pr.completed_files, pr.completed_bytes));
                eprintln!(
                    "GT_BENCH wall_ms={} motor_ms={motor_ms} arquivos={files} bytes={bytes} erros={} threads={}/{} copy_workers={}",
                    t0.elapsed().as_millis(),
                    task.error_count,
                    task.profile.scanners,
                    task.profile.workers,
                    task.progress.as_ref().and_then(|pr| pr.copy_workers).unwrap_or(0)
                );
                // A captura mostra os números finais da operação.
                self.page = Page::Operations;
                *shot = Some(self.frame_no + 30);
            }
            wait = shot.unwrap_or(u64::MAX);
        }
        if self.frame_no == wait {
            let done = std::sync::Arc::clone(&self.shot_done);
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                if let Err(err) = save_png(&out, &img) {
                    eprintln!("GT_SCREENSHOT {out}: {err}");
                }
                done.store(true, std::sync::atomic::Ordering::SeqCst);
                ctx2.request_repaint();
            });
        }
        if self.shot_done.load(std::sync::atomic::Ordering::SeqCst) {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn save_png(path: &str, img: &egui::ColorImage) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.size[0] as u32, img.size[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).map_err(std::io::Error::other)?;
    w.finish().map_err(std::io::Error::other)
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

/// Tamanho da janela principal a guardar nas preferências, ou `None` quando a medida não serve
/// (tela cheia, ou um tamanho menor que o mínimo, como no primeiro frame de uma janela).
fn window_size_to_save(size: Vec2, fullscreen: bool) -> Option<(i32, i32)> {
    let (w, h) = (size.x.round() as i32, size.y.round() as i32);
    (!fullscreen && w >= MIN_WINDOW_WIDTH && h >= MIN_WINDOW_HEIGHT).then_some((w, h))
}

/// Novo tamanho quando a janela não cabe no monitor; `None` se já cabe (ou o monitor é
/// desconhecido). Nunca encolhe abaixo do mínimo da janela.
fn size_fitting_monitor(size: Vec2, monitor: Vec2) -> Option<Vec2> {
    if monitor.x <= 0.0 || monitor.y <= 0.0 || (size.x <= monitor.x && size.y <= monitor.y) {
        return None;
    }
    Some(Vec2::new(
        size.x.min(monitor.x).max(MIN_WINDOW_WIDTH as f32),
        size.y.min(monitor.y).max(MIN_WINDOW_HEIGHT as f32),
    ))
}

// Uma cópia posterior pode conter exatamente os mesmos caminhos de um recorte antigo.
fn paste_source(sys: desktop::ClipboardFiles, local: &[PathBuf], cut: bool, published: bool) -> (Vec<PathBuf>, bool) {
    if !sys.paths.is_empty() || (sys.readable && published) {
        (sys.paths, sys.cut)
    } else if published && cut {
        // Não mover com base num recorte antigo quando a leitura do sistema falhar.
        (Vec::new(), false)
    } else {
        (local.to_vec(), cut)
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn endereco_seleciona_caminho_e_enter_envia_pesquisa() {
        let ctx = egui::Context::default();
        let mut app = GtApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        let dir = tempfile::tempdir().unwrap();
        app.ctrl.state.current_path = dir.path().join("Ação 🗂");
        let frame = |app: &mut GtApp, events| {
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 800.0))),
                events,
                ..Default::default()
            }, |ui| {
                fluent::begin(ui);
                if app.page == Page::Search {
                    app.search_page(ui);
                } else {
                    app.address_bar(ui);
                }
            });
            output.textures_delta.clear();
        };
        let click = |pos| vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ];
        frame(&mut app, vec![]);
        frame(&mut app, click(egui::pos2(1180.0, 400.0)));
        frame(&mut app, vec![]);
        frame(&mut app, vec![egui::Event::Text("novo".into())]);
        assert_eq!(app.address_edit.as_deref(), Some("novo"));
        app.page = Page::Search;
        app.ctrl.state.current_path = dir.path().to_path_buf();
        frame(&mut app, vec![]);
        frame(&mut app, click(egui::pos2(130.0, 155.0)));
        assert!(ctx.text_edit_focused());
        app.adv_search.name = "*.rs".into();
        frame(&mut app, vec![egui::Event::Key {
            key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE,
        }]);
        assert!(app.ctrl.state.is_searching);
    }

    #[test]
    fn colagem_respeita_copia_externa_depois_de_recortar() {
        let paths = vec![PathBuf::from("/tmp/a b")];
        let sys = |paths, cut, readable| desktop::ClipboardFiles { paths, cut, readable };
        assert_eq!(paste_source(sys(paths.clone(), false, true), &paths, true, true), (paths.clone(), false));
        assert_eq!(paste_source(sys(paths.clone(), true, true), &paths, false, true), (paths.clone(), true));
        assert_eq!(paste_source(sys(vec![], false, true), &paths, false, true), (vec![], false));
        assert_eq!(paste_source(sys(vec![], false, false), &paths, true, true), (vec![], false));
        assert_eq!(paste_source(sys(vec![], false, false), &paths, true, false), (paths.clone(), true));
    }

    #[test]
    fn guarda_tamanho_normal_e_ignora_medidas_invalidas() {
        assert_eq!(window_size_to_save(Vec2::new(1200.4, 799.6), false), Some((1200, 800)));
        // Tela cheia e medidas menores que o mínimo (janela ainda sem tamanho) não são gravadas.
        assert_eq!(window_size_to_save(Vec2::new(1920.0, 1080.0), true), None);
        assert_eq!(window_size_to_save(Vec2::new(0.0, 0.0), false), None);
        assert_eq!(window_size_to_save(Vec2::new(300.0, 900.0), false), None);
    }

    #[test]
    fn encolhe_so_quando_nao_cabe_no_monitor() {
        let monitor = Vec2::new(1920.0, 1080.0);
        assert_eq!(size_fitting_monitor(Vec2::new(1500.0, 900.0), monitor), None);
        assert_eq!(size_fitting_monitor(Vec2::new(2500.0, 900.0), monitor), Some(Vec2::new(1920.0, 900.0)));
        assert_eq!(size_fitting_monitor(Vec2::new(2500.0, 1400.0), monitor), Some(monitor));
        assert_eq!(size_fitting_monitor(Vec2::new(2500.0, 1400.0), Vec2::ZERO), None);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transfer {
    Copy,
    Move,
}

#[derive(Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

pub fn icon_button_small(ui: &mut egui::Ui, icon: &str, tip: &str) -> egui::Response {
    fluent::icon_button_small(ui, icon, tip, 22.0)
}

fn is_text_like(ext: &str) -> bool {
    matches!(
        ext,
        "" | "TXT" | "MD" | "RS" | "TOML" | "JSON" | "YAML" | "YML" | "XML" | "CSV" | "LOG" | "INI" | "CFG" | "CONF"
            | "SH" | "PY" | "JS" | "TS" | "C" | "H" | "CPP" | "HPP" | "CS" | "GO" | "JAVA" | "HTML" | "CSS" | "SQL"
            | "P" | "W" | "I" | "CLS" | "DESKTOP" | "LUA" | "RB" | "PHP" | "KT" | "FISH" | "ZSH"
    )
}

fn read_preview(path: &Path) -> String {
    use std::io::Read;
    let mut buf = [0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut buf))
        .unwrap_or(0);
    let buf = &buf[..n];
    if buf.contains(&0) {
        return t!("(conteúdo binário)", "(binary content)").to_string();
    }
    let text = String::from_utf8_lossy(buf);
    let mut out: String = text.lines().take(40).collect::<Vec<_>>().join("\n");
    if n == 4096 {
        out.push_str("\n…");
    }
    out
}

/// Largura do NavigationView aberto (rótulos curtos).
const NAV_W: f32 = 240.0;
/// Abaixo desta largura de área útil, barras quebram em linhas e o painel de pastas some.
const NARROW_W: f32 = 700.0;

impl GtApp {
    /// Página Explorador: abas, endereço e barra de comandos na camada base; árvore de pastas e
    /// detalhes nas laterais; a lista de arquivos na camada de conteúdo (padrão do Windows 11).
    fn explorer_page(&mut self, ui: &mut egui::Ui, win_w: f32) {
        let p = fluent::pal();
        egui::Panel::top("gt-titlebar")
            .exact_size(44.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin { left: 0, right: 8, top: 0, bottom: 0 }))
            .show(ui, |ui| self.title_strip(ui));

        egui::Panel::top("gt-address")
            .exact_size(48.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(p.layer).inner_margin(Margin::symmetric(10, 0)))
            .show(ui, |ui| self.address_row(ui));

        let narrow = ui.available_width() < NARROW_W;
        egui::Panel::top("gt-commands")
            .exact_size(if ui.available_width() < 520.0 { 84.0 } else { 46.0 })
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(p.layer).inner_margin(Margin::symmetric(10, 0)))
            .show(ui, |ui| self.list_toolbar(ui));

        let (dirs, bytes) = self.selection_totals();
        egui::Panel::bottom("gt-status")
            .exact_size(28.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(14, 0)))
            .show(ui, |ui| self.status_bar(ui, bytes));

        if self.ops_open {
            egui::Panel::bottom("gt-ops")
                .resizable(true)
                .default_size(220.0)
                .size_range(120.0..=520.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::NONE
                        .stroke(Stroke::new(1.0, p.stroke_divider))
                        .inner_margin(Margin::symmetric(16, 10)),
                )
                .show(ui, |ui| {
                    egui::Sides::new().show(
                        ui,
                        |ui| {
                            ui.label(fluent::body_strong(t!("Operações", "Operations")));
                        },
                        |ui| {
                            if fluent::icon_button(ui, fluent::icon::X, t!("Fechar painel", "Close panel")).clicked() {
                                self.ops_open = false;
                                self.ops_auto_close = None;
                            }
                        },
                    );
                    egui::ScrollArea::vertical().id_salt("ops-panel").auto_shrink([false, false]).show(ui, |ui| self.operations_list(ui));
                });
        }

        if self.show_sidebar && !narrow {
            egui::Panel::left("gt-sidebar")
                .resizable(true)
                .default_size(250.0)
                .size_range(180.0..=420.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin { left: 4, right: 6, top: 6, bottom: 6 }))
                .show(ui, |ui| self.sidebar(ui));
        }

        if self.show_details && win_w > 1000.0 {
            egui::Panel::right("gt-details")
                .resizable(true)
                .default_size(300.0)
                .size_range(230.0..=460.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin::same(16)))
                .show(ui, |ui| self.details_panel(ui, dirs, bytes));
        }

        fluent::content_layer(ui, |ui| {
            egui::Frame::NONE.inner_margin(Margin { left: 8, right: 8, top: 4, bottom: 0 }).show(ui, |ui| {
                self.file_list(ui);
            });
        });
    }
}

impl eframe::App for GtApp {
    #[cfg(target_os = "macos")]
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Em uma sessão de teste do macOS, a janela pode ficar encoberta.
        if std::env::var_os("GT_SCREENSHOT").is_some() && ctx.input(|i| i.viewport().visible() == Some(false)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // O compositor passa a receber o botão no Wayland. Encerra o gesto do
        // egui fora da janela para que o próximo clique não herde o arrasto.
        if self.dragged_out && matches!(self.native_drag, super::native_drag::NativeDrag::Wayland(_)) {
            self.dragged_out = false;
            input.events.insert(0, egui::Event::PointerButton {
                pos: egui::pos2(-1.0, -1.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            });
            input.events.insert(1, egui::Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        crate::fluent::begin(ui); // kit WinUI 3: sincroniza o tema e pinta a camada base
        let t0 = Instant::now();
        let ctx = ui.ctx().clone();
        super::translate_clipboard_keys(&ctx);
        self.poll_drive(&ctx);
        self.pump_events(&ctx);
        if self.frame_no == 0 {
            self.apply_sidebar_start_state();
        }
        self.handle_dialog_outcomes();
        self.track_geometry(&ctx);
        // Tamanho restaurado maior que o monitor atual (monitor trocado): encolhe para caber.
        if self.frame_no == 3
            && let Some(fit) = ctx.input(|i| {
                let v = i.viewport();
                let free = !v.maximized.unwrap_or(false) && !v.fullscreen.unwrap_or(false);
                v.monitor_size.filter(|_| free).and_then(|m| size_fitting_monitor(i.content_rect().size(), m))
            })
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(fit));
        }

        if self.last_hotplug_poll.elapsed() > Duration::from_secs(2) {
            self.last_hotplug_poll = Instant::now();
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if self.rename.is_none() && self.modal.is_none() && self.ctrl.directory_changed() {
                self.reload_keep_selection();
            }
            if self.ctrl.poll_storage_hotplug() {
                self.toast(t!("Unidades atualizadas", "Drives refreshed"), ToastKind::Info);
            }
        }
        // Repaint periódico leve apenas para o hotplug e animações; eventos chegam via notificador.
        let busy = self.ctrl.state.is_loading || self.ctrl.state.has_running_operations() || self.properties.iter().any(|w| w.is_running());
        ctx.request_repaint_after(if busy { Duration::from_millis(250) } else { Duration::from_secs(2) });

        if let Some(t) = self.search_debounce
            && t.elapsed() > Duration::from_millis(220)
        {
            self.search_debounce = None;
            self.apply_search_input();
        } else if self.search_debounce.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }

        // Pedido de fechar com operações em andamento → confirmação.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_confirmed {
            if self.ctrl.state.has_running_operations() || self.drive.busy() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.modal = Some(Modal::ConfirmQuit);
            } else if std::env::var_os("GT_SCREENSHOT").is_none() {
                self.track_geometry_ex(&ctx, true);
                self.remember_session();
                self.ctrl.state.save_settings();
            }
        }

        // Automação: GT_TYPE="car" digita esse texto na lista (frames 20, 21...), para testar a busca por digitação.
        if std::env::var_os("GT_SCREENSHOT").is_some()
            && let Ok(t) = std::env::var("GT_TYPE")
            && let Some(c) = t.chars().nth((self.frame_no as usize).wrapping_sub(20))
        {
            ctx.input_mut(|i| i.events.push(egui::Event::Text(c.to_string())));
        }
        self.handle_shortcuts(&ctx);
        let _p = fluent::pal();
        let win_w = ctx.content_rect().width();

        // ── Estrutura WinUI 3: NavigationView à esquerda + camada de conteúdo ──
        // Pedidos antigos de "abrir janela" viram troca de página.
        if std::mem::take(&mut self.adv_search_open) || std::mem::take(&mut self.results_open) {
            self.page = Page::Search;
        }
        if self.prefs.take().is_some() {
            self.page = Page::Settings;
        }
        if std::mem::take(&mut self.about_open) {
            self.page = Page::About;
        }
        let running = self.ctrl.state.active_operation_count();
        let ops_label = if running > 0 { tf!("Operações ({running})", "Operations ({running})") } else { t!("Operações", "Operations").to_string() };
        let items = [
            fluent::NavItem { page: Page::Explorer, icon: fluent::icon::FOLDER, label: t!("Explorador", "Explorer") },
            fluent::NavItem { page: Page::Search, icon: fluent::icon::MAGNIFYING_GLASS, label: t!("Pesquisa", "Search") },
            fluent::NavItem { page: Page::Drive, icon: fluent::icon::UPLOAD_SIMPLE, label: if self.drive.busy() { "Google Drive…" } else { "Google Drive" } },
            fluent::NavItem { page: Page::Operations, icon: I::STACK, label: ops_label.as_str() },
        ];
        let footer = [
            fluent::NavItem { page: Page::Settings, icon: fluent::icon::GEAR, label: t!("Configurações", "Settings") },
            fluent::NavItem { page: Page::About, icon: fluent::icon::INFO, label: t!("Sobre", "About") },
        ];
        fluent::nav_view(ui, &mut self.nav, NAV_W, &mut self.page, &items, &footer);

        match self.page {
            Page::Explorer => self.explorer_page(ui, win_w),
            Page::Search => {
                fluent::content_layer(ui, |ui| self.search_page(ui));
            }
            Page::Drive => {
                fluent::content_layer(ui, |ui| self.drive_page(ui));
            }
            Page::Operations => {
                fluent::content_layer(ui, |ui| self.operations_page(ui));
            }
            Page::Settings => {
                fluent::content_layer(ui, |ui| self.settings_page(ui));
            }
            Page::About => {
                fluent::content_layer(ui, |ui| self.about_page(ui));
            }
        }

        self.finish_item_drag(&ctx);
        self.show_windows(&ctx);
        self.show_modal(&ctx);
        self.handle_dropped_files(&ctx);
        self.paint_toasts(&ctx);
        self.frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
        self.frame_no += 1;
        self.automation(&ctx);
    }

    // O eframe só passa o contexto no backend OpenGL (Linux e macOS).
    fn on_exit(&mut self, #[cfg(not(windows))] _gl: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "linux")]
        {
            // Libera os proxies antes de o eframe destruir o display.
            self.native_drag = super::native_drag::NativeDrag::Unavailable;
        }
        self.ctrl.state.cancel_all_operations();
        if let Some(c) = self.ctrl.state.nav_cancel.take() {
            c.cancel();
        }
        for w in &self.properties {
            w.cancel();
        }
        // Capturas automáticas não alteram as preferências/abas do usuário.
        if std::env::var_os("GT_SCREENSHOT").is_none() {
            self.remember_session();
            self.ctrl.state.save_settings();
        }
    }
}
