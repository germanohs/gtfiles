//! Lista de arquivos virtualizada: desenha só as linhas visíveis (milhões de itens sem custo).
mod band;
mod empty;
mod menus;
mod row;

use eframe::egui::{self, Align2, Pos2, Rect, Sense, Stroke, Vec2};

pub use self::band::Band;
use self::band::{Viewport, scroll_request_id};
use self::row::RowEvents;
use super::app::GtApp;
use crate::core::models::SortColumn;
use crate::core::settings::ExplorerSettings;
use crate::fluent::{self, icon as I};

#[derive(Clone, Copy)]
struct Cols {
    width: f32,
    name: f32,
    location: f32,
    modified: f32,
    kind: f32,
    size: f32,
}

/// Larguras das colunas; 0 = escondida. Uma coluna aparece só se a preferência permitir e couber.
fn compute_cols(width: f32, searching: bool, settings: &ExplorerSettings) -> Cols {
    let modified = if settings.show_column_modified {
        150.0
    } else {
        0.0
    };
    let size = if settings.show_column_size { 96.0 } else { 0.0 };
    let kind = if settings.show_column_kind && width > 760.0 {
        118.0
    } else {
        0.0
    };
    let location = if searching && width > 900.0 {
        (width * 0.30).clamp(200.0, 420.0)
    } else {
        0.0
    };
    let name = (width - modified - size - kind - location - 16.0).max(160.0);
    Cols {
        width,
        name,
        location,
        modified,
        kind,
        size,
    }
}

impl GtApp {
    pub fn file_list(&mut self, ui: &mut egui::Ui) {
        let searching = self.ctrl.state.active_tab().active_search_request.is_some()
            || (self.ctrl.state.settings.search_subfolders
                && !self.ctrl.state.active_tab().search_text.trim().is_empty());
        let cols = compute_cols(ui.available_width(), searching, &self.ctrl.state.settings);
        let row_h = (self.ctrl.state.settings.file_row_height as f32).clamp(20.0, 72.0) + 4.0;
        self.list_header(ui, &cols);

        let n = self.ctrl.state.visible.len();
        if n == 0 {
            self.empty_state(ui);
            return;
        }

        // A preview is not authoritative. Selection and file actions wait for completion.
        if self.ctrl.state.is_loading {
            ui.disable();
        }
        // `show_rows` soma `item_spacing.y` à altura de cada linha; as linhas são alocadas sem
        // espaçamento, então zera aqui também. Sem isso a área virtual fica maior que a real e
        // "rolar até a linha" (setas, busca por digitação, item recém-criado) para antes do item.
        ui.spacing_mut().item_spacing.y = 0.0;
        let view_id = ui.scope_id().with("gt-list-view");
        let scroll = self.list_scroll_area(ui, row_h, view_id);
        let range_id = ui.scope_id().with("gt-visible-range");
        let mut events = RowEvents::default();
        let out = scroll.show_rows(ui, row_h, n, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.data_mut(|d| d.insert_temp(range_id, (range.start, range.end)));
            for row in range {
                self.list_row(ui, row, row_h, &cols, &mut events);
            }
        });

        let view = Viewport {
            inner: out.inner_rect,
            offset: out.state.clamped_offset().y,
            content_h: out.content_size.y,
            row_h,
            rows: n,
        };
        self.remember_offset(view.offset);
        ui.data_mut(|d| d.insert_temp(view_id, (view.offset, view.inner.height())));
        self.list_background(ui, &view, &mut events.band_start);
        self.selection_band(ui, &view, events.band_start);
        self.apply_row_action(events.action);
    }

    /// Cabeçalho de colunas do Windows 11: texto simples, divisórias finas, sem fundo.
    fn list_header(&mut self, ui: &mut egui::Ui, cols: &Cols) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(cols.width, 32.0), Sense::hover());
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, fluent::pal().stroke_divider),
        );
        let columns = [
            (t!("Nome", "Name"), cols.name, SortColumn::Name),
            (t!("Local", "Location"), cols.location, SortColumn::Location),
            (
                t!("Modificado em", "Date modified"),
                cols.modified,
                SortColumn::Modified,
            ),
            (t!("Tipo", "Type"), cols.kind, SortColumn::Extension),
            (t!("Tamanho", "Size"), cols.size, SortColumn::Size),
        ];
        let mut x = rect.left() + 8.0;
        for (label, w, col) in columns {
            if w > 0.0 {
                let cell =
                    Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, rect.height()));
                self.header_cell(ui, cell, label, col);
                x += w;
            }
        }
    }

    fn header_cell(&mut self, ui: &mut egui::Ui, r: Rect, label: &str, col: SortColumn) {
        let p = fluent::pal();
        let resp = ui.interact(r, ui.scope_id().with(("hdr", label)), Sense::click());
        let active = self.ctrl.state.active_tab().sort_column == col;
        if resp.hovered() {
            ui.painter().rect_filled(
                r.shrink2(Vec2::new(0.0, 3.0)),
                fluent::cr(fluent::RADIUS_CONTROL),
                p.subtle,
            );
        }
        if col != SortColumn::Name {
            ui.painter().vline(
                r.left(),
                (r.top() + 8.0)..=(r.bottom() - 8.0),
                Stroke::new(1.0, p.stroke_divider),
            );
        }
        let color = if resp.hovered() || active {
            p.text
        } else {
            p.text_secondary
        };
        let arrow = if active {
            if self.ctrl.state.active_tab().sort_ascending {
                I::CARET_UP
            } else {
                I::CARET_DOWN
            }
        } else {
            ""
        };
        // O tamanho é alinhado à direita, como os valores da coluna.
        let right = col == SortColumn::Size;
        let text_pos = if right {
            Pos2::new(r.right() - 22.0, r.center().y)
        } else {
            Pos2::new(r.left() + 4.0, r.center().y)
        };
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), color);
        let gx = if right {
            text_pos.x - galley.size().x
        } else {
            text_pos.x
        };
        let gw = galley.size().x;
        ui.painter().galley(
            Pos2::new(gx, r.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if !arrow.is_empty() {
            ui.painter().text(
                Pos2::new(gx + gw + 9.0, r.center().y),
                Align2::CENTER_CENTER,
                arrow,
                fluent::icon_font(11.0),
                color,
            );
        }
        if resp.clicked() {
            self.sort_by(col);
        }
    }

    fn sort_by(&mut self, col: SortColumn) {
        // As linhas trocam de lugar: cursor e âncora (Shift) seguem os itens.
        let item_at = |row: Option<usize>, v: &[usize]| row.and_then(|r| v.get(r).copied());
        let cursor = item_at(self.cursor_row, &self.ctrl.state.visible);
        let anchor = item_at(self.anchor_row, &self.ctrl.state.visible);
        self.ctrl.toggle_sort(col);
        let visible = &self.ctrl.state.visible;
        let row_of = |item: Option<usize>| item.and_then(|i| visible.iter().position(|&v| v == i));
        self.cursor_row = row_of(cursor);
        self.anchor_row = row_of(anchor);
    }

    /// Rolagem da lista, já com a posição pedida: linha a mostrar, volta à pasta ou retângulo.
    fn list_scroll_area(
        &mut self,
        ui: &egui::Ui,
        row_h: f32,
        view_id: egui::Id,
    ) -> egui::ScrollArea {
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("gt-file-list")
            .auto_shrink([false, false]);
        // Rolagem e altura visível do frame anterior, para trazer a linha pedida para a tela.
        if let Some(row) = self.scroll_to_row.take() {
            let (offset, view_h): (f32, f32) =
                ui.data(|d| d.get_temp(view_id)).unwrap_or((0.0, 0.0));
            let top = row as f32 * row_h;
            let bottom = top + row_h;
            if view_h <= 0.0 || top < offset {
                scroll = scroll.vertical_scroll_offset(top);
            } else if bottom > offset + view_h {
                scroll = scroll.vertical_scroll_offset((bottom - view_h).max(0.0));
            }
        }

        if !self.ctrl.state.is_loading
            && let Some(offset) = self.restore_offset.take()
        {
            scroll = scroll.vertical_scroll_offset(offset);
        }

        // Rolagem automática pedida pelo retângulo de seleção no frame anterior.
        if let Some(y) = ui.data_mut(|d| d.remove_temp::<f32>(scroll_request_id(ui))) {
            scroll = scroll.vertical_scroll_offset(y);
        }
        scroll
    }

    /// Guarda a rolagem da pasta atual, para quando se voltar a ela.
    fn remember_offset(&mut self, offset: f32) {
        if !self.ctrl.state.is_loading
            && self.ctrl.state.active_tab().search_text.is_empty()
            && self.ctrl.state.active_tab().active_search_request.is_none()
        {
            let path = &self.ctrl.state.active_tab().current_path;
            if self.offsets.front().is_none_or(|(p, _)| p != path) {
                self.offsets.retain(|(p, _)| p != path);
                self.offsets.push_front((path.clone(), 0.));
                self.offsets.truncate(64);
            }
            self.offsets.front_mut().unwrap().1 = offset;
        }
    }
}
