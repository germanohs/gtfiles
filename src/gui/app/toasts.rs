//! Avisos flutuantes breves.
use eframe::egui::{self, Align2, Color32, Margin, Pos2, RichText, Stroke};
use std::time::{Duration, Instant};

use super::GtApp;
use crate::fluent::{self, icon as I};

/// Notificação flutuante breve.
pub struct Toast {
    pub text: String,
    pub color: Color32,
    pub icon: &'static str,
    pub born: Instant,
}

#[derive(Clone, Copy)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl GtApp {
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

    pub(super) fn paint_toasts(&mut self, ctx: &egui::Context) {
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
