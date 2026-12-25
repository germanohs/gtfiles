//! Uma linha da lista: ícone, nome, colunas, edição do nome e cliques.
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::Cols;
use crate::core::models::{ExplorerItem, format_integer};
use crate::fluent::{self, icon as I};
use crate::gui::app::{GtApp, ToastKind};
use crate::gui::controls::{paint_row_background, text_job};

/// Folga depois do texto do nome que ainda conta como "em cima do item".
const NAME_HIT_PAD: f32 = 6.0;

pub(super) enum RowAction {
    Click { row: usize, shift: bool, ctrl: bool },
    Open(usize),
    Context,
}

/// O que foi pedido nas linhas neste quadro, aplicado depois de a lista ser desenhada.
#[derive(Default)]
pub(super) struct RowEvents {
    pub(super) action: Option<RowAction>,
    /// Arrasto iniciado em área vazia: (x na tela, y no conteúdo).
    pub(super) band_start: Option<Pos2>,
}

impl GtApp {
    pub(super) fn list_row(
        &mut self,
        ui: &mut egui::Ui,
        row: usize,
        row_h: f32,
        cols: &Cols,
        events: &mut RowEvents,
    ) {
        let Some(&idx) = self.ctrl.state.visible.get(row) else {
            return;
        };
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(cols.width, row_h), Sense::click_and_drag());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let selected = self.selected.contains(&idx);
        paint_row_background(
            ui,
            rect.shrink2(Vec2::new(2.0, 1.0)),
            selected,
            resp.hovered(),
            (row_h * 0.5).clamp(12.0, 18.0),
        );
        if self.cursor_row == Some(row) && !selected {
            ui.painter().rect_stroke(
                rect.shrink2(Vec2::new(2.0, 1.0)),
                fluent::cr(fluent::RADIUS_CONTROL),
                Stroke::new(1.0, fluent::fade(fluent::pal().text, 0.35)),
                StrokeKind::Inside,
            );
        }

        let item = &self.ctrl.state.all_items[idx];
        // Pasta que pode receber os itens arrastados (só calculado durante um arrasto).
        let drop_path = (self.drag.is_some() && item.is_directory).then(|| item.full_path.clone());

        let name_rect = Rect::from_min_max(
            Pos2::new(paint_icon(ui, item, rect, row_h), rect.top()),
            Pos2::new(rect.left() + cols.name - 6.0, rect.bottom()),
        );
        let renaming = matches!(&self.rename, Some((i, _, _)) if *i == idx);
        // Até onde vai o item (ícone + texto do nome); à direita disso a linha é área vazia
        // para efeito de arrasto, como na visão de detalhes do Windows Explorer.
        let name_end = if renaming {
            if self.rename_field(ui, name_rect, row_h, idx) {
                return;
            }
            name_rect.right()
        } else {
            paint_name(ui, &resp, item, name_rect)
        };
        paint_cells(ui, &self.ctrl.state.all_items[idx], rect, cols);

        self.row_clicks(ui, &resp, row, selected, events);
        // Arrasto que começa fora do ícone/nome inicia o retângulo de seleção; o que começa
        // em cima do item fica reservado para arrastar o próprio item.
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            if origin.x > name_end {
                events.band_start = Some(Pos2::new(
                    origin.x,
                    row as f32 * row_h + origin.y - rect.top(),
                ));
            } else if !renaming {
                self.begin_item_drag(row);
            }
        }
        if let Some(path) = drop_path {
            Self::drop_target(&mut self.drag, ui, rect.shrink2(Vec2::new(2.0, 1.0)), &path);
        }
        fluent::context_menu(&resp, |ui| self.item_context_menu(ui));
    }

    fn row_clicks(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        row: usize,
        selected: bool,
        events: &mut RowEvents,
    ) {
        let mods = ui.input(|i| i.modifiers);
        if resp.double_clicked() {
            events.action = Some(RowAction::Open(row));
        } else if resp.clicked() {
            events.action = Some(RowAction::Click {
                row,
                shift: mods.shift,
                ctrl: mods.command,
            });
        } else if resp.secondary_clicked() {
            events.action = Some(RowAction::Context);
            // Antes de o menu abrir: ele age sobre a seleção, que tem de conter este item.
            if !selected {
                self.select_row(row, false, false);
            }
        }
    }

    /// Edição do nome na própria linha. Devolve `true` quando o nome novo foi confirmado.
    fn rename_field(
        &mut self,
        ui: &mut egui::Ui,
        name_rect: Rect,
        row_h: f32,
        item: usize,
    ) -> bool {
        let (_, text, focus) = self.rename.as_mut().unwrap();
        let edit_rect = Rect::from_center_size(
            name_rect.center(),
            Vec2::new(name_rect.width(), (row_h - 4.0).min(26.0)),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
        let r = child.add(egui::TextEdit::singleline(text).desired_width(edit_rect.width()));
        if *focus {
            r.request_focus();
            *focus = false;
        }
        let enter = r.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter));
        let esc = child.input(|i| i.key_pressed(egui::Key::Escape));
        if enter {
            let new_name = text.clone();
            let src = self.ctrl.state.all_items[item].full_path.clone();
            self.rename = None;
            if let Err(err) = crate::app::controller::EntryEdit::rename(&src, &new_name)
                .and_then(|edit| self.begin_edit(ui.ctx(), edit))
            {
                self.toast(err, ToastKind::Error);
            }
            return true;
        } else if esc || r.lost_focus() {
            self.rename = None;
        }
        false
    }

    pub(super) fn apply_row_action(&mut self, action: Option<RowAction>) {
        if action.is_some() {
            self.nav_focus = None;
        }
        match action {
            Some(RowAction::Click { row, shift, ctrl }) => self.select_row(row, shift, ctrl),
            Some(RowAction::Open(row)) => {
                self.select_row(row, false, false);
                if let Some(item) = self.ctrl.state.visible_item(row) {
                    self.open_path(item.full_path.clone(), item.is_directory);
                }
            }
            // A seleção já foi ajustada na própria linha, antes de o menu abrir.
            Some(RowAction::Context) | None => {}
        }
    }
}

/// Ícone do item. Devolve onde o nome começa.
fn paint_icon(ui: &egui::Ui, item: &ExplorerItem, rect: Rect, row_h: f32) -> f32 {
    let (icon, color) = fluent::item_icon(item);
    let cy = rect.center().y;
    let cx = rect.left() + 12.0;
    let icon_size = (row_h * 0.62).clamp(14.0, 34.0);
    ui.painter().text(
        Pos2::new(cx + icon_size / 2.0, cy),
        Align2::CENTER_CENTER,
        icon,
        fluent::icon_fill_font(icon_size),
        color,
    );
    if item.is_symlink {
        ui.painter().text(
            Pos2::new(cx + icon_size - 2.0, cy + icon_size * 0.3),
            Align2::CENTER_CENTER,
            I::LINK,
            fluent::icon_font(10.0),
            fluent::pal().text_secondary,
        );
    }
    cx + icon_size + 8.0
}

/// Nome do item e selo de ocorrências. Devolve até onde vai o item.
fn paint_name(ui: &egui::Ui, resp: &egui::Response, item: &ExplorerItem, name_rect: Rect) -> f32 {
    let p = fluent::pal();
    let (name_x, cy) = (name_rect.left(), name_rect.center().y);
    let name_color = if item.name.starts_with('.') {
        p.text_secondary
    } else {
        p.text
    };
    // Uma quebra de linha no nome (válida no Linux) dividiria a linha em duas.
    let shown = if item.name.contains(char::is_control) {
        item.name.replace(char::is_control, "?")
    } else {
        item.name.clone()
    };
    let galley = ui.painter().layout_job(text_job(
        shown,
        egui::FontId::proportional(13.0),
        name_color,
    ));
    let painter = ui.painter().with_clip_rect(name_rect);
    painter.galley(
        Pos2::new(name_x, cy - galley.size().y / 2.0),
        galley.clone(),
        name_color,
    );
    if galley.size().x > name_rect.width() {
        resp.clone().on_hover_text(&item.name);
    }
    // Selo de ocorrências na pesquisa por conteúdo
    if let Some(cm) = &item.content_matches
        && galley.size().x + 70.0 < name_rect.width()
    {
        let txt = tf!("{} linhas", "{} lines", format_integer(cm.matching_lines));
        let g = ui.painter().layout_no_wrap(
            txt,
            egui::FontId::proportional(10.5),
            fluent::highlight_colors().1,
        );
        let pill = Rect::from_min_size(
            Pos2::new(name_x + galley.size().x + 8.0, cy - 9.0),
            Vec2::new(g.size().x + 12.0, 18.0),
        );
        ui.painter().rect_filled(
            pill,
            fluent::cr(fluent::RADIUS_OVERLAY),
            fluent::highlight_colors().0,
        );
        ui.painter().galley(
            Pos2::new(pill.left() + 6.0, cy - g.size().y / 2.0),
            g,
            fluent::highlight_colors().1,
        );
    }
    (name_x + galley.size().x + NAME_HIT_PAD).min(name_rect.right())
}

/// Colunas à direita do nome.
fn paint_cells(ui: &egui::Ui, item: &ExplorerItem, rect: Rect, cols: &Cols) {
    let p = fluent::pal();
    let cy = rect.center().y;
    let mut cx = rect.left() + 8.0 + cols.name;
    let small = egui::FontId::proportional(12.0);
    let mut cell = |text: &dyn Fn() -> String, w: f32, right: bool, color: Color32| {
        if w <= 0.0 {
            return;
        }
        let r = Rect::from_min_size(
            Pos2::new(cx + 4.0, rect.top()),
            Vec2::new(w - 10.0, rect.height()),
        );
        let painter = ui.painter().with_clip_rect(r);
        if right {
            painter.text(
                Pos2::new(r.right() - 12.0, cy),
                Align2::RIGHT_CENTER,
                text(),
                small.clone(),
                color,
            );
        } else {
            painter.text(
                Pos2::new(r.left(), cy),
                Align2::LEFT_CENTER,
                text(),
                small.clone(),
                color,
            );
        }
        cx += w;
    };
    cell(&|| item.location(), cols.location, false, p.text_tertiary);
    cell(
        &|| item.modified_short(),
        cols.modified,
        false,
        p.text_secondary,
    );
    cell(
        &|| {
            if item.is_directory {
                t!("Pasta", "Folder").to_string()
            } else {
                item.extension_display()
            }
        },
        cols.kind,
        false,
        p.text_tertiary,
    );
    cell(&|| item.size_display(), cols.size, true, p.text_secondary);
}
