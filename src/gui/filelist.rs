//! Lista de arquivos virtualizada: desenha só as linhas visíveis (milhões de itens sem custo).
use crate::fluent;
use std::collections::BTreeSet;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::app::{GtApp, ToastKind};
use super::desktop::DialogPurpose;
use super::modals::Modal;
use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::core::models::{SortColumn, folder_display_name, format_integer};
use crate::core::settings::ExplorerSettings;
use crate::fluent::icon as I;

#[derive(Clone, Copy)]
struct Cols {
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
        name,
        location,
        modified,
        kind,
        size,
    }
}

/// Folga depois do texto do nome que ainda conta como "em cima do item".
const NAME_HIT_PAD: f32 = 6.0;
/// Faixa junto às bordas da lista em que o arrasto do retângulo começa a rolar.
const BAND_EDGE: f32 = 8.0;
/// Velocidade da rolagem automática: px/s por px de distância além da borda.
const BAND_SCROLL_GAIN: f32 = 15.0;
/// Opacidade do preenchimento do retângulo de seleção.
const BAND_FILL_ALPHA: f32 = 0.2;
/// Faixa junto às bordas da lista que rola a lista enquanto itens são arrastados.
const DRAG_SCROLL_EDGE: f32 = fluent::SP_XL;

/// Retângulo de seleção (arrastar a partir de área vazia, como no Windows Explorer).
pub struct Band {
    /// Onde o arrasto começou: `x` na tela, `y` no conteúdo da lista (independe da rolagem).
    origin: Pos2,
    /// Ctrl/Shift no início do arrasto: o retângulo alterna os itens sobre a seleção que havia.
    additive: bool,
    /// Seleção no início do arrasto (vazia quando não é aditivo).
    base: BTreeSet<usize>,
    /// Linhas cobertas no último cálculo; a seleção só é refeita quando isto muda.
    rows: Option<(usize, usize)>,
}

enum RowAction {
    Click { row: usize, shift: bool, ctrl: bool },
    Open(usize),
    Context,
}

impl GtApp {
    pub fn file_list(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let searching = self.ctrl.state.active_tab().active_search_request.is_some()
            || (self.ctrl.state.settings.search_subfolders
                && !self.ctrl.state.active_tab().search_text.trim().is_empty());
        let width = ui.available_width();
        let cols = compute_cols(width, searching, &self.ctrl.state.settings);
        let row_h = (self.ctrl.state.settings.file_row_height as f32).clamp(20.0, 72.0) + 4.0;

        // ── Cabeçalho com ordenação ──
        // Cabeçalho de colunas do Windows 11: texto simples, divisórias finas, sem fundo.
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
        ui.painter().hline(
            hrect.x_range(),
            hrect.bottom() - 0.5,
            Stroke::new(1.0, p.stroke_divider),
        );
        let mut x = hrect.left() + 8.0;
        let mut header = |ui: &mut egui::Ui, label: &str, w: f32, col: SortColumn, right: bool| {
            if w <= 0.0 {
                return;
            }
            let r = Rect::from_min_size(Pos2::new(x, hrect.top()), Vec2::new(w, hrect.height()));
            let resp = ui.interact(r, ui.scope_id().with(("hdr", label)), Sense::click());
            let active = self.ctrl.state.active_tab().sort_column == col;
            if resp.hovered() {
                ui.painter().rect_filled(
                    r.shrink2(Vec2::new(0.0, 3.0)),
                    fluent::cr(fluent::RADIUS_CONTROL),
                    p.subtle,
                );
            }
            if x > hrect.left() + 9.0 {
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
            let text_pos = if right {
                Pos2::new(r.right() - 22.0, r.center().y)
            } else {
                Pos2::new(r.left() + 4.0, r.center().y)
            };
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                egui::FontId::proportional(12.5),
                color,
            );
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
                // As linhas trocam de lugar: cursor e âncora (Shift) seguem os itens.
                let item_at = |row: Option<usize>, v: &[usize]| row.and_then(|r| v.get(r).copied());
                let cursor = item_at(self.cursor_row, &self.ctrl.state.visible);
                let anchor = item_at(self.anchor_row, &self.ctrl.state.visible);
                self.ctrl.toggle_sort(col);
                let visible = &self.ctrl.state.visible;
                let row_of =
                    |item: Option<usize>| item.and_then(|i| visible.iter().position(|&v| v == i));
                self.cursor_row = row_of(cursor);
                self.anchor_row = row_of(anchor);
            }
            x += w;
        };
        header(ui, t!("Nome", "Name"), cols.name, SortColumn::Name, false);
        header(
            ui,
            t!("Local", "Location"),
            cols.location,
            SortColumn::Location,
            false,
        );
        header(
            ui,
            t!("Modificado em", "Date modified"),
            cols.modified,
            SortColumn::Modified,
            false,
        );
        header(
            ui,
            t!("Tipo", "Type"),
            cols.kind,
            SortColumn::Extension,
            false,
        );
        header(ui, t!("Tamanho", "Size"), cols.size, SortColumn::Size, true);

        let n = self.ctrl.state.visible.len();
        if n == 0 {
            self.empty_state(ui);
            return;
        }

        // A preview is not authoritative. Selection and file actions wait for completion.
        if self.ctrl.state.is_loading {
            ui.disable();
        }
        let mut action: Option<RowAction> = None;
        // Arrasto iniciado neste frame em área vazia: (x na tela, y no conteúdo).
        let mut band_start: Option<Pos2> = None;
        // `show_rows` soma `item_spacing.y` à altura de cada linha; as linhas são alocadas sem
        // espaçamento, então zera aqui também. Sem isso a área virtual fica maior que a real e
        // "rolar até a linha" (setas, busca por digitação, item recém-criado) para antes do item.
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("gt-file-list")
            .auto_shrink([false, false]);
        // Rolagem e altura visível do frame anterior, para trazer a linha pedida para a tela.
        let view_id = ui.scope_id().with("gt-list-view");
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
        let band_scroll_id = ui.scope_id().with("gt-band-scroll");
        if let Some(y) = ui.data_mut(|d| d.remove_temp::<f32>(band_scroll_id)) {
            scroll = scroll.vertical_scroll_offset(y);
        }

        let range_id = ui.scope_id().with("gt-visible-range");
        let out = scroll.show_rows(ui, row_h, n, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.data_mut(|d| d.insert_temp(range_id, (range.start, range.end)));
            for row in range {
                let Some(&idx) = self.ctrl.state.visible.get(row) else {
                    continue;
                };
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click_and_drag());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let selected = self.selected.contains(&idx);
                super::controls::paint_row_background(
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
                        Stroke::new(1.0, fluent::fade(p.text, 0.35)),
                        StrokeKind::Inside,
                    );
                }

                let item = &self.ctrl.state.all_items[idx];
                // Pasta que pode receber os itens arrastados (só calculado durante um arrasto).
                let drop_path =
                    (self.drag.is_some() && item.is_directory).then(|| item.full_path.clone());
                let (icon, color) = fluent::item_icon(item);
                let cy = rect.center().y;
                let mut cx = rect.left() + 12.0;
                // Ícone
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
                        p.text_secondary,
                    );
                }
                let name_x = cx + icon_size + 8.0;
                let name_rect = Rect::from_min_max(
                    Pos2::new(name_x, rect.top()),
                    Pos2::new(rect.left() + cols.name - 6.0, rect.bottom()),
                );

                // Nome (ou edição inline do nome)
                let renaming = matches!(&self.rename, Some((i, _, _)) if *i == idx);
                // Até onde vai o item (ícone + texto do nome); à direita disso a linha é área vazia
                // para efeito de arrasto, como na visão de detalhes do Windows Explorer.
                let mut name_end = name_rect.right();
                if renaming {
                    let (_, text, focus) = self.rename.as_mut().unwrap();
                    let edit_rect = Rect::from_center_size(
                        name_rect.center(),
                        Vec2::new(name_rect.width(), (row_h - 4.0).min(26.0)),
                    );
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
                    let r = child
                        .add(egui::TextEdit::singleline(text).desired_width(edit_rect.width()));
                    if *focus {
                        r.request_focus();
                        *focus = false;
                    }
                    let enter = r.lost_focus() && child.input(|i| i.key_pressed(egui::Key::Enter));
                    let esc = child.input(|i| i.key_pressed(egui::Key::Escape));
                    if enter {
                        let new_name = text.clone();
                        let src = item.full_path.clone();
                        self.rename = None;
                        if let Err(err) = crate::app::controller::EntryEdit::rename(&src, &new_name)
                            .and_then(|edit| self.begin_edit(ui.ctx(), edit))
                        {
                            self.toast(err, ToastKind::Error);
                        }
                        break;
                    } else if esc || r.lost_focus() {
                        self.rename = None;
                    }
                } else {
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
                    let galley = ui.painter().layout_job(super::controls::text_job(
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
                    name_end = (name_x + galley.size().x + NAME_HIT_PAD).min(name_rect.right());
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
                }
                cx = rect.left() + 8.0 + cols.name;

                let small = egui::FontId::proportional(12.0);
                let mut cell = |ui: &egui::Ui,
                                text: &dyn Fn() -> String,
                                w: f32,
                                right: bool,
                                color: Color32| {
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
                cell(
                    ui,
                    &|| item.location(),
                    cols.location,
                    false,
                    p.text_tertiary,
                );
                cell(
                    ui,
                    &|| item.modified_short(),
                    cols.modified,
                    false,
                    p.text_secondary,
                );
                cell(
                    ui,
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
                cell(
                    ui,
                    &|| item.size_display(),
                    cols.size,
                    true,
                    p.text_secondary,
                );

                let mods = ui.input(|i| i.modifiers);
                if resp.double_clicked() {
                    action = Some(RowAction::Open(row));
                } else if resp.clicked() {
                    action = Some(RowAction::Click {
                        row,
                        shift: mods.shift,
                        ctrl: mods.command,
                    });
                } else if resp.secondary_clicked() {
                    action = Some(RowAction::Context);
                    // Antes de o menu abrir: ele age sobre a seleção, que tem de conter este item.
                    if !selected {
                        self.select_row(row, false, false);
                    }
                }
                // Arrasto que começa fora do ícone/nome inicia o retângulo de seleção; o que começa
                // em cima do item fica reservado para arrastar o próprio item.
                if resp.drag_started_by(egui::PointerButton::Primary)
                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                {
                    if origin.x > name_end {
                        band_start = Some(Pos2::new(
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
        });

        // Clique no vazio limpa a seleção; botão direito no vazio abre o menu da pasta.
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
            self.offsets.front_mut().unwrap().1 = out.state.clamped_offset().y;
        }
        ui.data_mut(|d| {
            d.insert_temp(
                view_id,
                (out.state.clamped_offset().y, out.inner_rect.height()),
            )
        });
        let content_bottom = out.inner_rect.top() + n as f32 * row_h - out.state.clamped_offset().y;
        let empty = Rect::from_min_max(
            Pos2::new(
                out.inner_rect.left(),
                content_bottom.max(out.inner_rect.top()),
            ),
            out.inner_rect.right_bottom(),
        );
        if empty.height() > 4.0 {
            let r = ui.interact(
                empty,
                ui.scope_id().with("gt-list-empty"),
                Sense::click_and_drag(),
            );
            // Ctrl+clique no vazio preserva a seleção (como no Explorer); o botão direito sempre limpa.
            if (r.clicked() && !ui.input(|i| i.modifiers.command)) || r.secondary_clicked() {
                self.clear_selection();
            }
            if r.drag_started_by(egui::PointerButton::Primary)
                && let Some(origin) = ui.input(|i| i.pointer.press_origin())
            {
                band_start = Some(Pos2::new(
                    origin.x,
                    origin.y - out.inner_rect.top() + out.state.clamped_offset().y,
                ));
            }
            fluent::context_menu(&r, |ui| self.background_context_menu(ui));
        }

        // ── Retângulo de seleção ──
        if let Some(origin) = band_start {
            let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
            if !additive {
                self.selected.clear();
                self.selection_totals_cache = None;
            }
            self.rename = None;
            self.nav_focus = None;
            self.band = Some(Band {
                origin,
                additive,
                base: self.selected.clone(),
                rows: None,
            });
        }
        let (down, pointer, dt) = ui.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.latest_pos(),
                i.stable_dt,
            )
        });
        if !down {
            self.band = None;
        }
        let inner = out.inner_rect;
        let offset = out.state.clamped_offset().y;
        // Rolagem automática quando o cursor chega a `edge` px da borda (ou passa dela).
        let edge_scroll = |ui: &egui::Ui, pos: Pos2, edge: f32| {
            let over = if pos.y < inner.top() + edge {
                pos.y - (inner.top() + edge)
            } else if pos.y > inner.bottom() - edge {
                pos.y - (inner.bottom() - edge)
            } else {
                return;
            };
            let max_offset = (out.content_size.y - inner.height()).max(0.0);
            let step = (over + edge.copysign(over)) * BAND_SCROLL_GAIN * dt.min(0.05);
            let target = (offset + step).clamp(0.0, max_offset);
            if target != offset {
                // Aplicada no próximo frame (o estado da rolagem não tem como ser alterado daqui).
                ui.data_mut(|d| d.insert_temp(band_scroll_id, target));
                ui.ctx().request_repaint();
            }
        };
        // Arrastando itens: rola a lista quando o cursor fica junto à borda de cima ou de baixo.
        if self.item_drag_active()
            && let Some(pos) = pointer
            && inner.contains(pos)
        {
            edge_scroll(ui, pos, DRAG_SCROLL_EDGE);
        }
        if let (Some(band), Some(pos)) = (self.band.as_mut(), pointer) {
            // Ponta do retângulo presa à área visível; o que passa da borda vira rolagem.
            let end = Pos2::new(
                pos.x.clamp(inner.left(), inner.right()),
                pos.y.clamp(inner.top(), inner.bottom()),
            );
            let end_y = end.y - inner.top() + offset;
            let (y0, y1) = (band.origin.y.min(end_y), band.origin.y.max(end_y));
            // Interseção pela geometria das linhas (a lista é virtualizada: não depende do que está visível).
            let rows = (y1 >= 0.0 && y0 < n as f32 * row_h).then(|| {
                (
                    (y0.max(0.0) / row_h) as usize,
                    ((y1 / row_h) as usize).min(n - 1),
                )
            });
            if rows != band.rows {
                band.rows = rows;
                let mut sel = band.base.clone();
                if let Some((a, b)) = rows {
                    for &idx in &self.ctrl.state.visible[a..=b] {
                        if !band.additive || !sel.remove(&idx) {
                            sel.insert(idx);
                        }
                    }
                    let origin_row = ((band.origin.y.max(0.0) / row_h) as usize).min(n - 1);
                    self.anchor_row = Some(origin_row);
                    self.cursor_row = Some(if end_y >= band.origin.y { b } else { a });
                }
                self.selected = sel;
                self.selection_totals_cache = None;
                ui.ctx().request_repaint();
            }
            let origin = Pos2::new(band.origin.x, band.origin.y - offset + inner.top());
            let shape = Rect::from_two_pos(origin, end);
            let painter = ui.painter().with_clip_rect(inner);
            let accent = fluent::accent().fill;
            painter.rect_filled(shape, fluent::cr(0), fluent::fade(accent, BAND_FILL_ALPHA));
            painter.rect_stroke(
                shape,
                fluent::cr(0),
                Stroke::new(1.0, accent),
                StrokeKind::Inside,
            );
            edge_scroll(ui, pos, BAND_EDGE);
        }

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

    fn empty_state(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let st = &self.ctrl.state;
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click());
        let (icon, title, sub) = if st.is_loading || st.is_searching {
            (
                I::CIRCLE_NOTCH,
                if st.is_searching {
                    t!("Pesquisando…", "Searching…")
                } else {
                    t!("Carregando…", "Loading…")
                },
                st.status.clone(),
            )
        } else if !st.active_tab().search_text.trim().is_empty()
            || st.active_tab().active_search_request.is_some()
        {
            (
                I::MAGNIFYING_GLASS,
                t!("Nenhum resultado", "No results"),
                t!(
                    "Ajuste o filtro ou ative a pesquisa nas subpastas.",
                    "Adjust the filter or turn on search in subfolders."
                )
                .to_string(),
            )
        } else {
            (
                I::FOLDER_OPEN,
                t!("Pasta vazia", "Empty folder"),
                tf!(
                    "Arraste arquivos para cá ou use Colar ({}).",
                    "Drag files here or use Paste ({}).",
                    shortcut!("V")
                ),
            )
        };
        let c = rect.center() - Vec2::new(0.0, 30.0);
        if st.is_loading || st.is_searching {
            let t = ui.input(|i| i.time) as f32;
            let rot = egui::emath::Rot2::from_angle(t * 4.0);
            let galley = ui.painter().layout_no_wrap(
                icon.to_string(),
                fluent::icon_font(44.0),
                fluent::accent().fill,
            );
            let size = galley.size();
            let pos = c - rot * (size / 2.0);
            ui.painter().add(
                egui::epaint::TextShape::new(pos, galley, fluent::accent().fill)
                    .with_angle(rot.angle()),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            ui.painter()
                .circle_filled(c, 46.0, fluent::fade(fluent::accent().fill, 0.08));
            ui.painter().text(
                c,
                Align2::CENTER_CENTER,
                icon,
                fluent::icon_font(40.0),
                fluent::fade(fluent::accent().fill, 0.8),
            );
        }
        ui.painter().text(
            c + Vec2::new(0.0, 66.0),
            Align2::CENTER_CENTER,
            title,
            fluent::semibold_font(16.0),
            p.text,
        );
        ui.painter().text(
            c + Vec2::new(0.0, 90.0),
            Align2::CENTER_CENTER,
            sub,
            egui::FontId::proportional(12.5),
            p.text_tertiary,
        );
        fluent::context_menu(&resp, |ui| self.background_context_menu(ui));
    }

    pub fn item_context_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(250.0);
        let first = self.selection().next();
        let dir = first.is_some_and(|i| i.is_directory);
        let first = first.map(|i| i.full_path.clone());
        let has_selection = first.is_some();
        let single = has_selection && self.selected.len() == 1;
        // MenuFlyout do kit (ícone, rótulo, atalho; desabilitado quando não se aplica).
        let menu_item =
            |ui: &mut egui::Ui, icon: &str, label: &str, shortcut: &str, enabled: bool| -> bool {
                fluent::enabled_if(ui, enabled, |ui| {
                    fluent::menu_item(ui, Some(icon), label, shortcut)
                })
                .clicked()
            };

        if let Some(path) = first.as_ref() {
            if menu_item(
                ui,
                I::ARROW_SQUARE_OUT,
                t!("Abrir", "Open"),
                "Enter",
                single,
            ) {
                self.open_path(path.clone(), dir);
                ui.close();
            }
            if dir
                && menu_item(
                    ui,
                    I::PLUS,
                    t!("Abrir em nova aba", "Open in new tab"),
                    "",
                    single,
                )
            {
                self.open_tab(path.clone());
                ui.close();
            }
            if !dir
                && menu_item(
                    ui,
                    I::APP_WINDOW,
                    t!("Abrir com…", "Open with…"),
                    "",
                    single,
                )
            {
                self.modal = Some(Modal::open_with(ui.ctx(), path.clone()));
                ui.close();
            }
            if !dir
                && menu_item(
                    ui,
                    I::FOLDER_OPEN,
                    t!("Abrir local do arquivo", "Open file location"),
                    "",
                    single,
                )
            {
                if let Some(parent) = path.parent() {
                    self.navigate(parent.to_path_buf());
                }
                ui.close();
            }
        }
        fluent::divider(ui);
        if menu_item(
            ui,
            I::SCISSORS,
            t!("Recortar", "Cut"),
            shortcut!("X"),
            has_selection,
        ) {
            self.cut_selection_to_clipboard();
            ui.close();
        }
        if menu_item(
            ui,
            I::COPY,
            t!("Copiar", "Copy"),
            shortcut!("C"),
            has_selection,
        ) {
            self.copy_selection_to_clipboard();
            ui.close();
        }
        if menu_item(
            ui,
            I::CLIPBOARD,
            t!("Colar aqui", "Paste here"),
            shortcut!("V"),
            true,
        ) {
            self.paste_into(ui.ctx(), None, false);
            ui.close();
        }
        if let Some(path) = first.as_ref().filter(|_| single && dir)
            && menu_item(
                ui,
                I::CLIPBOARD,
                t!("Colar dentro desta pasta", "Paste into this folder"),
                "",
                true,
            )
        {
            self.paste_into(ui.ctx(), Some(path.clone()), false);
            ui.close();
        }
        if menu_item(
            ui,
            I::FOLDER_OPEN,
            t!("Copiar para…", "Copy to…"),
            "",
            has_selection,
        ) {
            let paths = self.selected_paths();
            let start = self.ctrl.state.active_tab().current_path.clone();
            self.dialogs.pick_folder(
                ui.ctx(),
                t!(
                    "Copiar para — escolha a pasta de destino",
                    "Copy to — choose the destination folder"
                ),
                &start,
                DialogPurpose::CopyTo(paths),
            );
            ui.close();
        }
        if menu_item(
            ui,
            I::ARROW_SQUARE_OUT,
            t!("Mover para…", "Move to…"),
            "",
            has_selection,
        ) {
            let paths = self.selected_paths();
            let start = self.ctrl.state.active_tab().current_path.clone();
            self.dialogs.pick_folder(
                ui.ctx(),
                t!(
                    "Mover para — escolha a pasta de destino",
                    "Move to — choose the destination folder"
                ),
                &start,
                DialogPurpose::MoveTo(paths),
            );
            ui.close();
        }
        if menu_item(ui, I::PENCIL_SIMPLE, t!("Renomear", "Rename"), "F2", single) {
            self.begin_rename_selected();
            ui.close();
        }
        if menu_item(
            ui,
            I::CLIPBOARD_TEXT,
            t!("Copiar caminho", "Copy path"),
            shortcut!("Shift+C"),
            has_selection,
        ) {
            self.copy_path_text(ui.ctx(), &self.selected_paths());
            ui.close();
        }
        // A ação alterna: o rótulo diz o que vai acontecer com esta pasta.
        let is_fav = first
            .as_ref()
            .is_some_and(|i| self.ctrl.state.favorites.iter().any(|f| f.path == *i));
        let fav_label = if is_fav {
            t!("Remover dos favoritos", "Remove from favorites")
        } else {
            t!("Favoritar pasta", "Add folder to favorites")
        };
        if menu_item(ui, I::STAR, fav_label, "", single && dir) {
            if let Some(path) = &first {
                self.ctrl.toggle_favorite_path(path);
            }
            ui.close();
        }
        fluent::divider(ui);
        if menu_item(
            ui,
            fluent::icon::UPLOAD_SIMPLE,
            t!("Backup no Google Drive…", "Back up to Google Drive…"),
            "",
            has_selection && !self.drive.busy(),
        ) {
            self.drive.select(self.selected_paths());
            self.page = super::pages::Page::Drive;
            ui.close();
        }
        ui.menu_button("7-Zip", |ui| {
            let is_archive = first
                .as_ref()
                .is_some_and(|i| !dir && SevenZipIntegration::is_archive(i));
            if fluent::enabled_if(ui, single && is_archive, |ui| {
                fluent::menu_item(ui, None, t!("Extrair aqui", "Extract here"), "")
            })
            .clicked()
            {
                if let Some(path) = &first {
                    self.ctrl.start_archive(
                        ArchiveAction::ExtractHere,
                        vec![path.clone()],
                        CompressionOptions::default(),
                    );
                    self.show_ops_panel();
                }
                ui.close();
            }
            if fluent::enabled_if(ui, single && is_archive, |ui| {
                fluent::menu_item(
                    ui,
                    None,
                    t!(
                        "Extrair para pasta com o nome do arquivo",
                        "Extract to a folder named after the file"
                    ),
                    "",
                )
            })
            .clicked()
            {
                if let Some(path) = &first {
                    self.ctrl.start_archive(
                        ArchiveAction::ExtractToFolder,
                        vec![path.clone()],
                        CompressionOptions::default(),
                    );
                    self.show_ops_panel();
                }
                ui.close();
            }
            if fluent::enabled_if(ui, has_selection, |ui| {
                fluent::menu_item(ui, None, t!("Compactar…", "Compress…"), "")
            })
            .clicked()
            {
                let paths = self.selected_paths();
                self.modal = Some(Modal::compress(paths));
                ui.close();
            }
        });
        if !cfg!(target_os = "macos") {
            self.administrator_menu(ui, has_selection);
        }
        if let Some(path) = first.as_ref()
            && single
            && dir
        {
            self.terminal_menu_items(ui, path, "");
        }
        if let Some(path) = first.as_ref()
            && single
            && dir
            && menu_item(
                ui,
                I::EXPORT,
                t!(
                    "Salvar lista de pastas e arquivos…",
                    "Save list of folders and files…"
                ),
                "",
                true,
            )
        {
            let suggested = self.ctrl.state.active_tab().current_path.join(tf!(
                "Lista_{}.txt",
                "List_{}.txt",
                folder_display_name(path)
            ));
            self.dialogs.save_file(
                ui.ctx(),
                t!(
                    "Salvar lista de pastas e arquivos",
                    "Save list of folders and files"
                ),
                &suggested,
                DialogPurpose::ExportTree(path.clone()),
            );
            ui.close();
        }
        fluent::divider(ui);
        if menu_item(
            ui,
            I::TRASH,
            t!("Excluir…", "Delete…"),
            "Delete",
            has_selection,
        ) {
            self.request_delete(false);
            ui.close();
        }
        if menu_item(
            ui,
            I::INFO,
            t!("Propriedades", "Properties"),
            "Alt+Enter",
            true,
        ) {
            let paths = self.selected_paths();
            self.open_properties(paths);
            ui.close();
        }
    }

    fn administrator_menu(&mut self, ui: &mut egui::Ui, has_selection: bool) {
        ui.menu_button(t!("Como administrador", "As administrator"), |ui| {
            let elev = crate::platform::elevation::elevation_label();
            if fluent::enabled_if(ui, has_selection, |ui| {
                fluent::menu_item(
                    ui,
                    None,
                    &tf!("Copiar para… ({elev})", "Copy to… ({elev})"),
                    "",
                )
            })
            .clicked()
            {
                let paths = self.selected_paths();
                let start = self.ctrl.state.active_tab().current_path.clone();
                self.dialogs.pick_folder(
                    ui.ctx(),
                    t!(
                        "Copiar como administrador — destino",
                        "Copy as administrator — destination"
                    ),
                    &start,
                    DialogPurpose::CopyAsRootTo(paths),
                );
                ui.close();
            }
            if fluent::enabled_if(ui, has_selection, |ui| {
                fluent::menu_item(
                    ui,
                    None,
                    &tf!("Mover para… ({elev})", "Move to… ({elev})"),
                    "",
                )
            })
            .clicked()
            {
                let paths = self.selected_paths();
                let start = self.ctrl.state.active_tab().current_path.clone();
                self.dialogs.pick_folder(
                    ui.ctx(),
                    t!(
                        "Mover como administrador — destino",
                        "Move as administrator — destination"
                    ),
                    &start,
                    DialogPurpose::MoveAsRootTo(paths),
                );
                ui.close();
            }
            if fluent::menu_item(
                ui,
                None,
                &tf!(
                    "Colar aqui ({elev}) — copia, ou move se recortado",
                    "Paste here ({elev}) — copies, or moves if cut"
                ),
                "",
            )
            .clicked()
            {
                self.paste_into(ui.ctx(), None, true);
                ui.close();
            }
            if fluent::enabled_if(ui, has_selection, |ui| {
                fluent::menu_item(ui, None, &tf!("Excluir… ({elev})", "Delete… ({elev})"), "")
            })
            .clicked()
            {
                self.request_delete(true);
                ui.close();
            }
        });
    }

    pub fn background_context_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(240.0);
        if fluent::menu_item(ui, Some(I::FOLDER_PLUS), t!("Nova pasta", "New folder"), "").clicked()
        {
            self.modal = Some(Modal::new_folder());
            ui.close();
        }
        if fluent::menu_item(
            ui,
            Some(I::FILE_PLUS),
            t!("Novo arquivo vazio", "New empty file"),
            "",
        )
        .clicked()
        {
            self.modal = Some(Modal::new_file());
            ui.close();
        }
        if fluent::menu_item(ui, Some(I::CLIPBOARD), t!("Colar", "Paste"), "").clicked() {
            self.paste_into(ui.ctx(), None, false);
            ui.close();
        }
        if !cfg!(target_os = "macos")
            && fluent::menu_item(
                ui,
                Some(I::SHIELD_CHECK),
                &tf!(
                    "Colar como administrador ({})",
                    "Paste as administrator ({})",
                    crate::platform::elevation::elevation_label()
                ),
                "",
            )
            .clicked()
        {
            self.paste_into(ui.ctx(), None, true);
            ui.close();
        }
        fluent::divider(ui);
        if fluent::menu_item(ui, Some(I::ARROW_CLOCKWISE), t!("Atualizar", "Refresh"), "").clicked()
        {
            self.ctrl.reload();
            ui.close();
        }
        let hidden = self.ctrl.state.show_hidden;
        if fluent::menu_item(
            ui,
            Some(if hidden { I::EYE_SLASH } else { I::EYE }),
            &tf!(
                "{} ocultos",
                "{} hidden files",
                if hidden {
                    t!("Esconder", "Hide")
                } else {
                    t!("Mostrar", "Show")
                }
            ),
            "",
        )
        .clicked()
        {
            self.set_show_hidden(!hidden);
            ui.close();
        }
        let here = self.ctrl.state.active_tab().current_path.clone();
        self.terminal_menu_items(ui, &here, "Shift+F4");
        if fluent::menu_item(
            ui,
            Some(I::EXPORT),
            t!(
                "Salvar lista desta pasta e subpastas…",
                "Save list of this folder and subfolders…"
            ),
            "",
        )
        .clicked()
        {
            let dir = self.ctrl.state.active_tab().current_path.clone();
            let suggested = dir.join(t!("Lista_de_pastas.txt", "Folder_list.txt"));
            self.dialogs.save_file(
                ui.ctx(),
                t!(
                    "Salvar lista de pastas e arquivos",
                    "Save list of folders and files"
                ),
                &suggested,
                DialogPurpose::ExportTree(dir),
            );
            ui.close();
        }
        fluent::divider(ui);
        if fluent::menu_item(
            ui,
            Some(I::INFO),
            t!("Propriedades da pasta", "Folder properties"),
            "",
        )
        .clicked()
        {
            self.open_properties(Vec::new());
            ui.close();
        }
    }
}
