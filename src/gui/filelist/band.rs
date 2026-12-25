//! Retângulo de seleção, área vazia da lista e rolagem automática nas bordas.
use eframe::egui::{self, Pos2, Rect, Sense, Stroke, StrokeKind};
use std::collections::BTreeSet;

use crate::fluent;
use crate::gui::app::GtApp;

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

/// Parte visível da lista depois de desenhada.
pub(super) struct Viewport {
    pub(super) inner: Rect,
    pub(super) offset: f32,
    pub(super) content_h: f32,
    pub(super) row_h: f32,
    pub(super) rows: usize,
}

/// Onde fica o pedido de rolagem automática, atendido no quadro seguinte.
pub(super) fn scroll_request_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("gt-band-scroll")
}

/// Rolagem automática quando o cursor chega a `edge` px da borda (ou passa dela).
fn edge_scroll(ui: &egui::Ui, view: &Viewport, pos: Pos2, edge: f32) {
    let inner = view.inner;
    let over = if pos.y < inner.top() + edge {
        pos.y - (inner.top() + edge)
    } else if pos.y > inner.bottom() - edge {
        pos.y - (inner.bottom() - edge)
    } else {
        return;
    };
    let max_offset = (view.content_h - inner.height()).max(0.0);
    let dt = ui.input(|i| i.stable_dt).min(0.05);
    let step = (over + edge.copysign(over)) * BAND_SCROLL_GAIN * dt;
    let target = (view.offset + step).clamp(0.0, max_offset);
    if target != view.offset {
        // Aplicada no próximo frame (o estado da rolagem não tem como ser alterado daqui).
        ui.data_mut(|d| d.insert_temp(scroll_request_id(ui), target));
        ui.ctx().request_repaint();
    }
}

impl GtApp {
    /// Área abaixo da última linha: clique limpa a seleção, botão direito abre o menu da pasta e
    /// arrasto começa o retângulo de seleção.
    pub(super) fn list_background(
        &mut self,
        ui: &mut egui::Ui,
        view: &Viewport,
        band_start: &mut Option<Pos2>,
    ) {
        let content_bottom = view.inner.top() + view.rows as f32 * view.row_h - view.offset;
        let empty = Rect::from_min_max(
            Pos2::new(view.inner.left(), content_bottom.max(view.inner.top())),
            view.inner.right_bottom(),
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
                *band_start = Some(Pos2::new(
                    origin.x,
                    origin.y - view.inner.top() + view.offset,
                ));
            }
            fluent::context_menu(&r, |ui| self.background_context_menu(ui));
        }
    }

    pub(super) fn selection_band(
        &mut self,
        ui: &egui::Ui,
        view: &Viewport,
        band_start: Option<Pos2>,
    ) {
        if let Some(origin) = band_start {
            self.start_band(ui, origin);
        }
        let (down, pointer) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
        if !down {
            self.band = None;
        }
        let Some(pos) = pointer else { return };
        let inner = view.inner;
        // Arrastando itens: rola a lista quando o cursor fica junto à borda de cima ou de baixo.
        if self.item_drag_active() && inner.contains(pos) {
            edge_scroll(ui, view, pos, DRAG_SCROLL_EDGE);
        }
        if let Some(band) = self.band.take() {
            // Ponta do retângulo presa à área visível; o que passa da borda vira rolagem.
            let end = Pos2::new(
                pos.x.clamp(inner.left(), inner.right()),
                pos.y.clamp(inner.top(), inner.bottom()),
            );
            self.band = Some(self.select_band(ui, view, band, end));
            edge_scroll(ui, view, pos, BAND_EDGE);
        }
    }

    fn start_band(&mut self, ui: &egui::Ui, origin: Pos2) {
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

    /// Seleciona as linhas cobertas pelo retângulo, da origem até `end`, e o desenha.
    fn select_band(&mut self, ui: &egui::Ui, view: &Viewport, mut band: Band, end: Pos2) -> Band {
        let &Viewport {
            inner,
            offset,
            row_h,
            rows: n,
            ..
        } = view;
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
        band
    }
}
