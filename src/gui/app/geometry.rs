//! Tamanho e posição da janela principal: medição, gravação e ajuste ao monitor.
use eframe::egui::{self, Vec2};
use std::time::{Duration, Instant};

use super::GtApp;
use crate::core::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};

impl GtApp {
    /// Guarda tamanho, posição e abas nas preferências, no máximo a cada 300 ms (`force` ignora o prazo).
    pub(super) fn track_geometry(&mut self, ctx: &egui::Context, force: bool) {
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

    /// Tamanho restaurado maior que o monitor atual (monitor trocado): encolhe para caber.
    pub(super) fn fit_to_monitor(&self, ctx: &egui::Context) {
        if let Some(fit) = ctx.input(|i| {
            let v = i.viewport();
            let free = !v.maximized.unwrap_or(false) && !v.fullscreen.unwrap_or(false);
            v.monitor_size
                .filter(|_| free)
                .and_then(|m| size_fitting_monitor(i.content_rect().size(), m))
        }) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(fit));
        }
    }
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
mod tests {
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
