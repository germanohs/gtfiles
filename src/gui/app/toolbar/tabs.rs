//! Abas das pastas abertas, no alto da página do explorador.
use kit_rune::prelude::*;
use kit_rune::rune::{Drag, Phase};
use kit_rune::rune_kit::ControlSize;

use crate::build_info;
use crate::core::models::{IconKind, folder_display_name};
use crate::gui::app::GtApp;
use crate::gui::controls::{separator, tool};
use crate::gui::filelist::kind_color;
use crate::gui::icons;

const HEIGHT: f32 = 44.0;
const TAB_MAX_W: f32 = 220.0;
const TAB_MIN_W: f32 = 104.0;
const GAP: f32 = 4.0;

impl GtApp {
    pub(in crate::gui::app) fn move_active_tab(&mut self, delta: isize) {
        let st = &mut self.ctrl.state;
        let from = st.active_tab_index();
        st.move_tab(from, from.saturating_add_signed(delta));
    }

    fn drag_tab(&mut self, from: usize, shown: std::ops::Range<usize>, d: &Drag) {
        // A ordem só muda ao soltar. Esc ou sair da faixa cancela a operação.
        self.tab_drag = None;
        if d.cancelled() || d.dx.abs() < 4.0 || !(0.0..=d.h).contains(&d.y) {
            return;
        }
        let offset = ((d.x + GAP / 2.0) / (d.w + GAP)).floor() as isize;
        let Some(to) = from
            .checked_add_signed(offset)
            .filter(|i| shown.contains(i))
        else {
            return;
        };
        match d.phase {
            Phase::Move if from != to => self.tab_drag = Some((from, to)),
            Phase::Up => {
                self.ctrl.state.move_tab(from, to);
            }
            _ => {}
        }
    }

    pub(in crate::gui::app) fn tab_strip(&self, k: &Kit, width: f32) -> El {
        let st = &self.ctrl.state;
        let (active, count) = (st.active_tab_index(), st.tabs().len());
        let version = width >= 1000.0 && count < 4;
        let moves = count > 1;
        // Mesmo na largura mínima, deixe duas abas lado a lado para o arraste.
        let button = if width < 480.0 { 30.0 } else { 36.0 };
        let slot = button + GAP;
        let room = width
            - 20.0
            - slot
            - if version { 260.0 } else { 0.0 }
            - if moves { 2.0 * slot + 13.0 } else { 0.0 };
        // Reserva o botão +, as setas e os intervalos antes de dividir o espaço.
        // Com muitas abas, mantém uma faixa em torno da aba ativa.
        let fit = |room: f32| (((room + GAP) / (TAB_MIN_W + GAP)) as usize).clamp(1, count);
        let overflow = fit(room) < count;
        let room = if overflow { room - 2.0 * slot } else { room };
        let shown = fit(room);
        let first = active.saturating_sub(shown / 2).min(count - shown);
        let tab_w = ((room + GAP) / shown as f32 - GAP).clamp(TAB_MIN_W, TAB_MAX_W);
        let tabs = (first..first + shown).map(|i| {
            let title = folder_display_name(&st.tabs()[i].current_path);
            let tab = self.tab(k, i, title, tab_w, i == active, moves);
            if moves {
                tab.on_drag(move |s: &mut GtApp, d: &mut Drag, _| {
                    s.drag_tab(i, first..first + shown, d)
                })
            } else {
                tab
            }
        });
        let step = |forward| {
            let (glyph, label, key, delta) = if forward {
                (
                    &icon::CARET_RIGHT,
                    t!("Próxima aba", "Next tab"),
                    "next-tab",
                    1,
                )
            } else {
                (
                    &icon::CARET_LEFT,
                    t!("Aba anterior", "Previous tab"),
                    "previous-tab",
                    -1,
                )
            };
            tool(glyph, label)
                .side(button)
                .on_press(move |s: &mut GtApp| s.cycle_tab(delta))
                .build(k)
                .key(key)
                .keyboard_focus_only()
        };
        let move_button = |right: bool| {
            let (glyph, label, key, disabled, delta) = if right {
                (
                    &icon::ARROW_RIGHT,
                    t!(
                        "Mover aba para a direita (Ctrl+Shift+PageDown)",
                        "Move tab right (Ctrl+Shift+PageDown)"
                    ),
                    "move-tab-right",
                    active + 1 == count,
                    1,
                )
            } else {
                (
                    &icon::ARROW_LEFT,
                    t!(
                        "Mover aba para a esquerda (Ctrl+Shift+PageUp)",
                        "Move tab left (Ctrl+Shift+PageUp)"
                    ),
                    "move-tab-left",
                    active == 0,
                    -1,
                )
            };
            tool(glyph, label)
                .side(button)
                .disabled(disabled)
                .on_press(move |s: &mut GtApp| s.move_active_tab(delta))
                .build(k)
                .key(key)
                .keyboard_focus_only()
        };
        let new_tab = tool(&icon::PLUS, shortcut!("Nova aba", "New tab", "T"))
            .side(button)
            .on_press(|s: &mut GtApp| {
                let path = s.ctrl.state.active_tab().current_path.clone();
                s.open_tab(path);
            })
            .build(k)
            .key("new-tab")
            .keyboard_focus_only();
        row()
            .key("tabs")
            .w_full()
            .h(HEIGHT)
            .px(8.0)
            .gap(GAP)
            .items_center()
            .fill(k.c.bg_deep)
            .children(overflow.then(|| step(false)))
            .child(
                row()
                    .key("tablist")
                    .role("tablist")
                    .label(t!("Pastas abertas", "Open folders"))
                    .min_w(0.0)
                    .h_full()
                    .gap(GAP)
                    .items_center()
                    .children(tabs),
            )
            .children(overflow.then(|| step(true)))
            .child(new_tab)
            .children(moves.then(|| separator(k)))
            .children(moves.then(|| move_button(false)))
            .children(moves.then(|| move_button(true)))
            .child(el().grow(1.0))
            .children(version.then(|| {
                text(format!(
                    "GT Files  v{} · {}",
                    build_info::APP_VERSION,
                    build_info::BUILD_DATE
                ))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .pr(8.0)
            }))
    }

    fn tab(&self, k: &Kit, i: usize, title: String, w: f32, on: bool, closable: bool) -> El {
        let ink = if on { k.c.text_base } else { k.c.text_muted };
        let label = text(title.clone())
            .font(if on { k.ty.small_medium } else { k.ty.small })
            .color(ink)
            .truncate()
            .grow(1.0)
            .min_w(0.0);
        let mut tab = row()
            .key(format!("tab{i}"))
            .role("tab")
            .label(title.clone())
            .help(
                self.ctrl.state.tabs()[i]
                    .current_path
                    .to_string_lossy()
                    .into_owned(),
            )
            .a11y_selected(on)
            .focusable(true)
            .keyboard_focus_only()
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .w(w)
            .h(32.0)
            .pl(10.0)
            .pr(4.0)
            .gap(8.0)
            .radius(8.0)
            .items_center()
            .on_press(move |s: &mut GtApp| s.switch_tab(i))
            .on_middle_press(move |s: &mut GtApp| s.close_tab(i))
            .child(icon(&icons::FOLDER_FILL, 15.0).color(kind_color(k, IconKind::Folder)))
            .child(label);
        if closable {
            tab = tab.child(
                tool(&icon::X, t!("Fechar aba", "Close tab"))
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut GtApp| s.close_tab(i))
                    .build(k)
                    .key("close")
                    .keyboard_focus_only(),
            );
        }
        if let Some((from, to)) = self.tab_drag
            && i == to
        {
            let edge = if from < to {
                [0.0, 3.0, 0.0, 0.0]
            } else {
                [0.0, 0.0, 0.0, 3.0]
            };
            return tab.fill(k.c.hover).border_sides(edge, k.c.border_focus);
        }
        if on {
            tab.fill(k.c.bg_base).border(1.0, k.c.border_muted)
        } else {
            tab.hover(k.c.hover)
        }
    }
}
