//! Estado da interface, ciclo de vida da janela e composição da página do explorador.
mod actions;
mod automation;
mod details;
mod navigation;
mod shortcuts;
mod toolbar;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Margin, Pos2, RichText, Stroke, Vec2};

use super::background::Request;
use super::desktop::NativeDialogs;
use super::modals::Modal;
use super::network_dialog::NetworkForm;
use super::pages::{AdvancedSearchForm, Page};
use super::properties::PropertiesWindow;
use crate::app::controller::ExplorerController;
use crate::app::file_operations::normalize_lexical;
use crate::core::models::format_integer;
use crate::core::parallel::{available_threads, recommended_io_threads};
use crate::core::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};
use crate::fluent::{self, icon as I};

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
        let icon = super::app_icon();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let icon_tex = cc
            .egui_ctx
            .load_texture("gt-app-icon", image, egui::TextureOptions::LINEAR);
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
            icon_tex,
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
        self.ctrl
            .state
            .operations
            .iter()
            .filter(|t| t.error_count > 0)
            .count()
    }

    /// Fecha o painel aberto por `show_ops_panel` quando não há mais operação em andamento.
    /// Se alguma terminou com erro, o painel fica aberto para o erro ser visto.
    fn auto_close_ops_panel(&mut self) {
        let Some(failed_before) = self.ops_auto_close else {
            return;
        };
        if self.ctrl.state.has_running_operations() {
            return;
        }
        self.ops_auto_close = None;
        if self.failed_operation_count() <= failed_before {
            self.ops_open = false;
        }
    }

    fn pump_events(&mut self, ctx: &egui::Context) {
        if self.modal.is_none() {
            self.poll_paste();
        }
        let (_, out) = self.ctrl.poll_events();
        self.auto_close_ops_panel();
        if out.directory_loaded {
            self.clear_selection_cache();
            self.cargo_dir_cache = None;
            // A árvore reflete pastas novas/removidas da pasta recarregada; a lista antiga fica até a nova chegar.
            let cur = self.ctrl.state.active_tab().current_path.clone();
            if self.tree_children.contains_key(&cur) {
                self.tree_refresh(&cur);
            }
            // A lista mudou: índices antigos deixam de valer. Re-seleciona por caminho quando pedido.
            self.selected.clear();
            self.rename = None;
            if !self.reselect.is_empty() {
                let wanted: std::collections::HashSet<PathBuf> =
                    std::mem::take(&mut self.reselect).into_iter().collect();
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
            self.page = Page::Search;
            if let Some(res) = &self.ctrl.state.last_search_result {
                let found = self.ctrl.state.all_items.len();
                let msg = tf!(
                    "Pesquisa concluída: {} resultado(s) em {}",
                    "Search completed: {} result(s) in {}",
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
                    self.tree_children
                        .retain(|k, _| self.tree_expanded.contains(k));
                }
                self.tree_children.insert(path, std::sync::Arc::new(list));
            }
        }
        let submitted = if out.directory_loaded {
            self.submitted_address
                .take()
                .filter(|(v, _)| *v == self.ctrl.state.load_version)
        } else {
            None
        };
        if let Some(msg) = out.load_failed.clone() {
            // Pasta sem permissão/removida: avisa e volta para onde estava (não fica "preso" nela).
            let failed = self.ctrl.state.active_tab().current_path.clone();
            if self.ctrl.state.active_tab().active_search_request.is_none()
                && self.ctrl.revert_failed_navigation()
            {
                self.after_navigation();
                self.reselect_after_nav(failed.clone());
                self.toast(
                    format!(
                        "{} — {}",
                        crate::core::models::folder_display_name(&failed),
                        msg
                    ),
                    ToastKind::Error,
                );
            } else {
                self.toast(msg, ToastKind::Error);
            }
            if let Some((_, text)) = submitted {
                self.address_edit = Some(text);
                self.focus_address = true;
            }
        }
        if out.hotplug_refreshed {
            self.toast(
                t!("Unidades atualizadas", "Drives refreshed"),
                ToastKind::Info,
            );
        }
        if let Some((msg, is_err)) = out.toast_notice {
            self.toast(
                msg,
                if is_err {
                    ToastKind::Error
                } else {
                    ToastKind::Success
                },
            );
        }
        if let Some((title, body)) = out.dialog_error {
            // Um diálogo aberto (conflito de cópia, exclusão, nome digitado) não pode sumir por
            // causa de um erro que chegou em segundo plano: o conflito descartado nunca seria copiado.
            if self.modal.is_some() {
                self.toast(format!("{title} — {body}"), ToastKind::Error);
            } else {
                self.modal = Some(Modal::Message {
                    title,
                    body,
                    error: true,
                });
            }
        }
        for change in out.transfers {
            self.undo.record_transfer(change);
        }
        for id in &out.operations_finished {
            if let Some(task) = self.ctrl.state.operations.iter().find(|t| t.id == *id) {
                let (kind, text) = if task.error_count > 0 {
                    (
                        ToastKind::Warning,
                        format!("{} — {}", task.summary, task.status_text),
                    )
                } else if task.status_text.starts_with("Cancel") {
                    (
                        ToastKind::Info,
                        tf!("{} — cancelada", "{} — canceled", task.summary),
                    )
                } else {
                    (
                        ToastKind::Success,
                        tf!("{} — concluída", "{} — completed", task.summary),
                    )
                };
                self.toast(text, kind);
            }
        }
        if out.reload_directory
            && !self.ctrl.state.is_searching
            && self.ctrl.state.active_tab().active_search_request.is_none()
        {
            self.reload_keep_selection();
        }
        if let Some(path) = out.navigate_to {
            self.navigate(path);
        }
        self.poll_edit();
        self.conflicts.extend(out.conflicts);
        if self.ctrl.state.close_after_cancel || self.close_after_edit {
            self.conflicts.clear();
        } else if self.modal.is_none()
            && let Some(request) = self.conflicts.pop_front()
        {
            self.modal = Some(Modal::CopyConflict(request));
        }
        if self.close_after_edit && !self.undo.busy() {
            self.close_after_edit = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if (out.should_close_window || self.ctrl.state.close_after_cancel)
            && !self.ctrl.state.has_running_operations()
            && !self.drive.busy()
            && !self.undo.busy()
        {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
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
            let size = info
                .inner_rect
                .map_or_else(|| ctx.content_rect().size(), |r| r.size());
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

    fn paint_toasts(&mut self, ctx: &egui::Context) {
        let p = fluent::pal();
        let now = Instant::now();
        self.toasts
            .retain(|t| now.duration_since(t.born) < Duration::from_millis(4200));
        if self.toasts.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 44.0;
        let mut next_delay = Duration::from_secs(4);
        for (i, t) in self.toasts.iter().enumerate().rev() {
            let age = now.duration_since(t.born).as_secs_f32();
            let fade = if age > 3.6 {
                next_delay = next_delay.min(Duration::from_millis(50));
                ((4.2 - age) / 0.6).clamp(0.0, 1.0)
            } else if age < 0.15 {
                next_delay = next_delay.min(Duration::from_millis(33));
                (age / 0.15).clamp(0.0, 1.0)
            } else {
                // Platô estático (opacidade 1.0): agenda um único despertar no início do fade-out.
                next_delay = next_delay.min(Duration::from_secs_f32((3.6 - age).max(0.05)));
                1.0
            };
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
                            ui.label(
                                RichText::new(t.icon)
                                    .font(fluent::icon_font(16.0))
                                    .color(t.color),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(&t.text).size(12.5).color(p.text))
                                    .wrap(),
                            );
                        });
                    });
            });
            y -= resp.response.rect.height() + 8.0;
        }
        ctx.request_repaint_after(next_delay);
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

#[cfg(test)]
mod window_tests {
    use super::*;

    #[test]
    fn guarda_tamanho_normal_e_ignora_medidas_invalidas() {
        assert_eq!(
            window_size_to_save(Vec2::new(1200.4, 799.6), false),
            Some((1200, 800))
        );
        // Tela cheia e medidas menores que o mínimo (janela ainda sem tamanho) não são gravadas.
        assert_eq!(window_size_to_save(Vec2::new(1920.0, 1080.0), true), None);
        assert_eq!(window_size_to_save(Vec2::new(0.0, 0.0), false), None);
        assert_eq!(window_size_to_save(Vec2::new(300.0, 900.0), false), None);
    }

    #[test]
    fn encolhe_so_quando_nao_cabe_no_monitor() {
        let monitor = Vec2::new(1920.0, 1080.0);
        assert_eq!(
            size_fitting_monitor(Vec2::new(1500.0, 900.0), monitor),
            None
        );
        assert_eq!(
            size_fitting_monitor(Vec2::new(2500.0, 900.0), monitor),
            Some(Vec2::new(1920.0, 900.0))
        );
        assert_eq!(
            size_fitting_monitor(Vec2::new(2500.0, 1400.0), monitor),
            Some(monitor)
        );
        assert_eq!(
            size_fitting_monitor(Vec2::new(2500.0, 1400.0), Vec2::ZERO),
            None
        );
    }
}

pub use crate::app::state::Transfer;

#[derive(Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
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
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: 0,
                right: 8,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| self.title_strip(ui));

        egui::Panel::top("gt-address")
            .exact_size(48.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(p.layer)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ui, |ui| self.address_row(ui));

        let narrow = ui.available_width() < NARROW_W;
        egui::Panel::top("gt-commands")
            .exact_size(if ui.available_width() < 520.0 {
                84.0
            } else {
                46.0
            })
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(p.layer)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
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
                            if fluent::icon_button(
                                ui,
                                fluent::icon::X,
                                t!("Fechar painel", "Close panel"),
                            )
                            .clicked()
                            {
                                self.ops_open = false;
                                self.ops_auto_close = None;
                            }
                        },
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("ops-panel")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.operations_list(ui));
                });
        }

        if !narrow {
            egui::Panel::left("gt-sidebar")
                .resizable(true)
                .default_size(250.0)
                .size_range(180.0..=420.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin {
                    left: 4,
                    right: 6,
                    top: 6,
                    bottom: 6,
                }))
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
            egui::Frame::NONE
                .inner_margin(Margin {
                    left: 8,
                    right: 8,
                    top: 4,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    self.file_list(ui);
                });
        });
    }
}

impl eframe::App for GtApp {
    #[cfg(target_os = "macos")]
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Em uma sessão de teste do macOS, a janela pode ficar encoberta.
        if std::env::var_os("GT_SCREENSHOT").is_some()
            && ctx.input(|i| i.viewport().visible() == Some(false))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // O compositor passa a receber o botão no Wayland. Encerra o gesto do
        // egui fora da janela para que o próximo clique não herde o arrasto.
        if self.dragged_out
            && matches!(self.native_drag, super::native_drag::NativeDrag::Wayland(_))
        {
            self.dragged_out = false;
            input.events.insert(
                0,
                egui::Event::PointerButton {
                    pos: egui::pos2(-1.0, -1.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            );
            input.events.insert(1, egui::Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_system_accent(ui.ctx());
        crate::fluent::begin(ui); // kit WinUI 3: sincroniza o tema e pinta a camada base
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
                v.monitor_size
                    .filter(|_| free)
                    .and_then(|m| size_fitting_monitor(i.content_rect().size(), m))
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
            self.ctrl.poll_storage_hotplug();
        }
        // Repaint periódico leve apenas para o hotplug e animações; eventos chegam via notificador.
        let busy = self.ctrl.state.is_loading
            || self.ctrl.state.has_running_operations()
            || self.properties.iter().any(|w| w.is_running());
        ctx.request_repaint_after(if busy {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(2)
        });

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
            if self.undo.busy() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_after_edit = true;
                self.toast(
                    t!(
                        "Aguardando o fim da edição…",
                        "Waiting for the edit to finish…"
                    ),
                    ToastKind::Info,
                );
            } else if self.ctrl.state.has_running_operations() || self.drive.busy() {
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
        let win_w = ctx.content_rect().width();

        // ── Estrutura WinUI 3: NavigationView à esquerda + camada de conteúdo ──
        let running = self.ctrl.state.active_operation_count();
        let ops_label = if running > 0 {
            tf!("Operações ({running})", "Operations ({running})")
        } else {
            t!("Operações", "Operations").to_string()
        };
        let items = [
            fluent::NavItem {
                page: Page::Explorer,
                icon: fluent::icon::FOLDER,
                label: t!("Explorador", "Explorer"),
            },
            fluent::NavItem {
                page: Page::Search,
                icon: fluent::icon::MAGNIFYING_GLASS,
                label: t!("Pesquisa", "Search"),
            },
            fluent::NavItem {
                page: Page::Drive,
                icon: fluent::icon::UPLOAD_SIMPLE,
                label: if self.drive.busy() {
                    "Google Drive…"
                } else {
                    "Google Drive"
                },
            },
            fluent::NavItem {
                page: Page::Operations,
                icon: I::STACK,
                label: ops_label.as_str(),
            },
        ];
        let footer = [
            fluent::NavItem {
                page: Page::Settings,
                icon: fluent::icon::GEAR,
                label: t!("Configurações", "Settings"),
            },
            fluent::NavItem {
                page: Page::About,
                icon: fluent::icon::INFO,
                label: t!("Sobre", "About"),
            },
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
        self.show_properties(&ctx);
        self.network_window(&ctx);
        self.show_modal(&ctx);
        self.handle_dropped_files(&ctx);
        self.paint_toasts(&ctx);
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
        // O processo termina logo após on_exit: espera a última gravação.
        self.ctrl.state.finish_settings_writer();
    }
}
