//! Barra de comandos da lista. O espaço disponível define quais rótulos cabem
//! sem deslocar a lista quando uma operação ou pesquisa começa.
mod address;
mod commands;
mod tabs;

use kit_rune::prelude::*;

pub(in crate::gui) use self::commands::Action;
use super::GtApp;
use crate::gui::controls::{quiet, separator, tool};
use crate::gui::pages::Page;

impl GtApp {
    pub(super) fn list_toolbar(&self, k: &Kit, width: f32) -> El {
        let mut actions = Action::visible(&self.ctrl.state.settings);
        if !self.details_available() {
            actions.retain(|&a| a != Action::Details);
        }
        let count = actions.len();
        if count == 0 {
            return el().h(0.0);
        }

        let (side, gap) = if width < 500.0 {
            (27.0, 1.0)
        } else if width < 620.0 {
            (30.0, 2.0)
        } else {
            (34.0, 3.0)
        };
        let show_count = width >= 500.0 && actions.contains(&Action::Operations);
        // Margens, separadores e contador têm lugar reservado mesmo com a fila vazia.
        let fixed = 16.0
            + 2.0 * (9.0 + gap)
            + (side + gap) * count as f32
            + if show_count { 36.0 } else { 0.0 };
        let mut space = width - fixed;
        let mut labels = Vec::new();
        // Espaço adicional dos rótulos em português e inglês, em pontos.
        for (action, extra) in [
            (Action::NewFolder, 98.0),
            (Action::Permissions, 100.0),
            (Action::ExtractFolder, 148.0),
            (Action::CopyPath, 122.0),
            (Action::Properties, 116.0),
            (Action::Compress, 100.0),
            (Action::Details, 90.0),
            (Action::History, 92.0),
            (Action::NewFile, 115.0),
            (Action::Duplicate, 100.0),
            (Action::ExtractHere, 110.0),
            (Action::Undo, 86.0),
            (Action::SelectAll, 128.0),
        ] {
            if space >= extra && actions.contains(&action) {
                labels.push(action);
                space -= extra;
            }
        }
        let mut bar = row()
            .key("commands")
            .role("toolbar")
            .label(t!("Comandos", "Commands"))
            .w_full()
            .px(8.0)
            .pb(6.0)
            .gaps(2.0, gap)
            .flex_wrap()
            .items_center()
            .on_secondary_press(|s: &mut GtApp, _, tx| {
                s.select_page(Page::Settings);
                tx.scroll_center_in_instant("body", "toolbar-order");
            });
        // Ao misturar categorias, os separadores e o espaço elástico
        // deixariam de representar os grupos. Mantenha a sequência contínua.
        let group = |a: &Action| Action::GROUPS.iter().position(|g| g.contains(a));
        let grouped = actions.iter().map(group).is_sorted();
        let mut previous = None;
        for action in actions {
            let current = group(&action);
            if grouped && current != previous {
                if current == Some(3) {
                    bar = bar.child(el().grow(1.0));
                } else if previous.is_some() {
                    bar = bar.child(separator(k));
                }
            }
            previous = current;
            let button = self.command_button(k, action, side, labels.contains(&action));
            if action == Action::Operations
                && show_count
                && self.ctrl.state.active_operation_count() > 0
            {
                let badge = text(self.ctrl.state.active_operation_count().to_string())
                    .font(k.ty.small_medium)
                    .color(k.c.text_accent)
                    .px(3.0);
                bar = bar.child(row().items_center().child(button).child(badge));
            } else {
                bar = bar.child(button);
            }
        }
        bar
    }

    fn command_button(&self, k: &Kit, action: Action, side: f32, show_label: bool) -> El {
        let (key, mut glyph, label) = action.info();
        let hint = action.hint(self);
        let disabled = action.disabled(self);
        let pressed = match action {
            Action::Hidden => {
                let hidden = self.ctrl.visible_hidden();
                if !hidden {
                    glyph = &icon::EYE_SLASH;
                }
                Some(hidden)
            }
            Action::Details => Some(self.ctrl.state.settings.show_details_panel),
            Action::Operations => Some(self.ops_open),
            _ => None,
        };
        let run = move |s: &mut GtApp, tx: &mut Tx| action.run(s, tx);
        let button = if show_label {
            let mut button = quiet(glyph, label).disabled(disabled);
            if let Some(on) = pressed {
                button = button.pressed(on);
            }
            button.on_press(run).build(k).help(hint)
        } else {
            let mut button = tool(glyph, &hint).side(side).disabled(disabled);
            if let Some(on) = pressed {
                button = button.pressed(on);
            }
            button.on_press(run).build(k)
        };
        button.key(key).keyboard_focus_only()
    }
}
