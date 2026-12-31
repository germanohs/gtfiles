//! Página do explorador: disposição dos painéis em torno da lista de arquivos.
use kit_rune::prelude::*;
use kit_rune::rune::{Key, PointerButton};
use kit_rune::rune_kit::SplitPane;

use super::{GtApp, NARROW_W};
use crate::gui::controls::tool;
use crate::gui::pages::Page;

/// Largura da janela a partir da qual o painel de detalhes cabe.
const DETAILS_MIN_W: f32 = 1000.0;

/// Tamanho dos painéis em volta da lista, em pontos.
pub struct Panes {
    sidebar: f32,
    details: f32,
    operations: f32,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            sidebar: 250.0,
            details: 300.0,
            operations: 220.0,
        }
    }
}

impl GtApp {
    /// O painel de detalhes está na tela: só então a prévia do item é lida.
    pub(in crate::gui) fn details_visible(&self) -> bool {
        self.page == Page::Explorer
            && self.ctrl.state.settings.show_details_panel
            && self.details_available()
    }

    pub(super) fn details_available(&self) -> bool {
        self.explorer_width.get()
            >= DETAILS_MIN_W.max(self.panes.sidebar + self.panes.details + 450.0)
    }

    pub(super) fn explorer_page(&self, k: &Kit, size: (f32, f32), layer: &mut Vec<El>) -> El {
        let (width, height) = size;
        let mut list_w = width;
        let sidebar = width >= NARROW_W;
        let details = self.details_visible();
        if sidebar {
            list_w -= self.panes.sidebar;
        }
        if details {
            list_w -= self.panes.details;
        }
        let list = col()
            .w_full()
            .h_full()
            .min_w(0.0)
            .px(8.0)
            // Sem as margens e as linhas que separam os painéis.
            .child(self.file_list(k, list_w - 18.0));
        let mut body = list;
        if details {
            body = self.details_split(k, body, self.details_panel(k), list_w);
        }
        if sidebar {
            body = self.sidebar_split(k, self.sidebar(k, self.panes.sidebar), body, width);
        }
        if self.ops_open {
            // Abas, endereço, comandos e barra de status ocupam o resto da altura.
            body = self.operations_split(k, body, (height - 160.0).max(200.0));
        }
        let page = col()
            .key("explorer")
            .w_full()
            .h_full()
            .fill(k.c.bg_base)
            .on_button(|s: &mut GtApp, button, _| match button {
                PointerButton::Back => {
                    s.nav_back();
                    true
                }
                PointerButton::Forward => {
                    s.nav_forward();
                    true
                }
                _ => false,
            })
            // Num campo de texto, Alt+seta andaria por palavra.
            .on_key_preview(|s: &mut GtApp, ev, tx| {
                tx.text_focused()
                    && ev.mods.alt
                    && matches!(ev.key, Key::Left | Key::Right)
                    && s.on_key(ev, tx)
            })
            .child(self.tab_strip(k, width))
            .child(self.address_row(k, width))
            .child(self.list_toolbar(k, width))
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
                    .child(body),
            )
            .child(self.status_bar(k, width));
        self.with_menu(page, k, layer)
    }

    fn sidebar_split(&self, k: &Kit, sidebar: El, rest: El, total: f32) -> El {
        SplitPane::horizontal(self.panes.sidebar / total, sidebar, rest)
            .key("sidebar-split")
            .label(t!("Largura do painel esquerdo", "Left pane width"))
            .on_change(move |s: &mut GtApp, ratio| {
                s.panes.sidebar = (ratio * total).clamp(180.0, 420.0);
            })
            .build(k)
    }

    /// `list_w` é a largura que sobra para a lista.
    fn details_split(&self, k: &Kit, list: El, details: El, list_w: f32) -> El {
        let total = list_w + self.panes.details;
        SplitPane::horizontal(list_w / total, list, details)
            .key("details-split")
            .label(t!("Largura do painel de detalhes", "Details pane width"))
            .on_change(move |s: &mut GtApp, ratio| {
                s.panes.details = ((1.0 - ratio) * total).clamp(230.0, 460.0);
            })
            .build(k)
    }

    fn operations_split(&self, k: &Kit, rest: El, total: f32) -> El {
        let close = tool(&icon::X, t!("Fechar painel", "Close panel"))
            .on_press(|s: &mut GtApp| {
                s.ops_open = false;
                s.ops_auto_close = None;
            })
            .build(k)
            .key("close-operations")
            .keyboard_focus_only();
        let panel = col()
            .key("operations-panel")
            .w_full()
            .h_full()
            .px(16.0)
            .pt(8.0)
            .gap(8.0)
            .fill(k.c.bg_base)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(4.0)
                    .child(text(t!("Operações", "Operations")).font(kit_rune::theme::HEADING))
                    .child(el().grow(1.0))
                    .children(self.clear_session_button(k))
                    .child(
                        Button::new(t!("Histórico", "History"))
                            .variant(kit_rune::rune_kit::ButtonVariant::Ghost)
                            .control_size(kit_rune::rune_kit::ControlSize::Small)
                            .on_press(|s: &mut GtApp| s.open_history())
                            .build(k)
                            .help(shortcut!(
                                "Histórico de operações",
                                "Operation history",
                                "Shift+H"
                            ))
                            .key("panel-history"),
                    )
                    .child(close),
            )
            .child(self.operations_list(k));
        let height = self.panes.operations.min(total - 120.0);
        SplitPane::vertical(1.0 - height / total, rest, panel)
            .key("operations-split")
            .label(t!(
                "Altura do painel de operações",
                "Operations pane height"
            ))
            .on_change(move |s: &mut GtApp, ratio| {
                s.panes.operations = ((1.0 - ratio) * total).clamp(120.0, 520.0);
            })
            .build(k)
    }
}
