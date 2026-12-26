//! Ponteiro na lista: cliques, menu do botão direito e o retângulo de seleção.
use std::collections::BTreeSet;

use kit_rune::prelude::*;
use kit_rune::rune::{Drag, Phase, PointerEvent};

use crate::gui::app::GtApp;
use crate::gui::menus::MenuKind;

/// Quanto o ponteiro anda com o botão apertado até virar arrasto.
const DRAG_START: f32 = 4.0;
/// Faixa junto às bordas da lista em que o retângulo de seleção começa a rolar.
const BAND_EDGE: f32 = 8.0;

/// Retângulo de seleção (arrastar a partir de área vazia, como no Windows Explorer).
pub struct Band {
    /// Onde o arrasto começou: `x` na lista, `y` no conteúdo (independe da rolagem).
    origin: [f32; 2],
    /// Onde o ponteiro está, na área visível da lista.
    end: [f32; 2],
    /// Ctrl/Shift no início do arrasto: o retângulo alterna os itens sobre a seleção que havia.
    additive: bool,
    /// Seleção no início do arrasto (vazia quando não é aditivo).
    base: BTreeSet<usize>,
    /// Linhas cobertas no último cálculo; a seleção só é refeita quando isto muda.
    rows: Option<(usize, usize)>,
}

impl GtApp {
    /// Linha na altura `y` da área visível da lista.
    fn row_at(&self, y: f32) -> Option<usize> {
        let row = ((y + self.list.offset) / self.row_height()) as usize;
        (y >= 0.0 && row < self.ctrl.state.visible.len()).then_some(row)
    }

    /// Botão principal em qualquer ponto da lista fora do ícone e do nome.
    pub(super) fn list_pointer(&mut self, d: &mut Drag, tx: &mut Tx) {
        if d.phase == Phase::Up {
            self.list.drag_scroll = 0.0;
        }
        if self.list_blocked() {
            // Solto durante uma recarga, o retângulo termina do mesmo jeito.
            if d.phase == Phase::Up {
                self.band = None;
            }
            return;
        }
        match d.phase {
            Phase::Down => {
                tx.focus("list", false);
                self.rename = None;
            }
            Phase::Move => {
                if self.band.is_none() {
                    if d.dx.abs().max(d.dy.abs()) < DRAG_START {
                        return;
                    }
                    self.start_band(
                        [d.start_x, d.start_y],
                        d.press_mods.cmd || d.press_mods.shift,
                    );
                }
                if let Some(band) = &mut self.band {
                    band.end = [d.x.clamp(0.0, d.w), d.y.clamp(0.0, d.h)];
                }
                self.stretch_band();
                self.scroll_at_edge(d.y, BAND_EDGE);
            }
            Phase::Up => {
                if self.band.take().is_some() || d.cancelled() {
                    return;
                }
                let mods = d.press_mods;
                match self.row_at(d.start_y) {
                    Some(row) => self.click_row(row, d.clicks, mods.shift, mods.cmd),
                    // Ctrl+clique no vazio preserva a seleção, como no Explorer.
                    None if !mods.cmd => self.clear_selection(),
                    None => {}
                }
            }
        }
    }

    /// Botão direito: menu do item sob o ponteiro ou, no vazio, o da pasta. Pela tecla Menu, o dos
    /// itens selecionados ou, sem nenhum, o da pasta.
    pub(super) fn list_menu(&mut self, at: PointerEvent, tx: &mut Tx) {
        if self.list_blocked() {
            return;
        }
        tx.focus("list", false);
        let mut point = at.window();
        if tx.by_keys() {
            // Pelo teclado, `at` é só o canto da lista: o menu abre junto da linha do cursor.
            let next = self.cursor_row.map_or(0, |row| row + 1);
            let below = next as f32 * self.row_height() - self.list.offset;
            point.y += below.clamp(0.0, at.h) - at.y;
        } else if let Some(row) = self.row_at(at.y) {
            // O menu age sobre a seleção, que tem de conter este item.
            if !self.selected.contains(&self.ctrl.state.visible[row]) {
                self.select_row(row, false, false);
            }
        } else {
            self.clear_selection();
        }
        self.nav_focus = None;
        let kind = if self.selected.is_empty() {
            MenuKind::Folder
        } else {
            MenuKind::Items
        };
        self.open_menu(kind, point);
    }

    fn start_band(&mut self, origin: [f32; 2], additive: bool) {
        if !additive {
            self.selected.clear();
            self.selection_totals_cache.set(None);
        }
        self.nav_focus = None;
        self.band = Some(Band {
            origin: [origin[0], origin[1] + self.list.offset],
            end: origin,
            additive,
            base: self.selected.clone(),
            rows: None,
        });
    }

    /// Seleciona as linhas cobertas pelo retângulo. Devolve `false` se não há um em andamento.
    pub(super) fn stretch_band(&mut self) -> bool {
        let Some(mut band) = self.band.take() else {
            return false;
        };
        let (row_h, n) = (self.row_height(), self.ctrl.state.visible.len());
        let end_y = band.end[1] + self.list.offset;
        let (y0, y1) = (band.origin[1].min(end_y), band.origin[1].max(end_y));
        // Interseção pela geometria das linhas: não depende do que está montado.
        let rows = (n > 0 && y1 >= 0.0 && y0 < n as f32 * row_h).then(|| {
            (
                (y0.max(0.0) / row_h) as usize,
                ((y1 / row_h) as usize).min(n - 1),
            )
        });
        if rows != band.rows {
            band.rows = rows;
            let mut selected = band.base.clone();
            if let Some((a, b)) = rows {
                for &idx in &self.ctrl.state.visible[a..=b] {
                    if !band.additive || !selected.remove(&idx) {
                        selected.insert(idx);
                    }
                }
                let origin_row = ((band.origin[1].max(0.0) / row_h) as usize).min(n - 1);
                self.anchor_row = Some(origin_row);
                self.cursor_row = Some(if end_y >= band.origin[1] { b } else { a });
            }
            self.selected = selected;
            self.selection_totals_cache.set(None);
        }
        self.band = Some(band);
        true
    }

    /// O desenho do retângulo, por cima da lista.
    pub(super) fn band_box(&self, k: &Kit) -> Option<El> {
        let band = self.band.as_ref()?;
        let origin_y = band.origin[1] - self.list.offset;
        let (x0, x1) = (
            band.origin[0].min(band.end[0]),
            band.origin[0].max(band.end[0]),
        );
        let top = origin_y.min(band.end[1]).max(0.0);
        let bottom = origin_y.max(band.end[1]).min(self.list.height);
        Some(
            el().key("band")
                .absolute(x0, top)
                .size(x1 - x0, (bottom - top).max(1.0))
                .fill(k.c.bg_accent.alpha(0.2))
                .border(1.0, k.c.bg_accent)
                .a11y_hidden(),
        )
    }
}
