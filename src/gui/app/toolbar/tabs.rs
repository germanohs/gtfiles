//! Abas na barra de título, como no Explorador do Windows 11.
use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};

use crate::build_info;
use crate::core::models::{IconKind, folder_display_name};
use crate::fluent::{self, icon as I};
use crate::gui::app::GtApp;
use crate::gui::controls::text_job;

impl GtApp {
    /// Linha 1 (Mica): ícone do app + abas, como a barra de título do Explorador do Windows 11.
    pub(in crate::gui::app) fn title_strip(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(9.0);
                ui.add(egui::Image::new((self.icon_tex.id(), Vec2::splat(20.0))));
            });
            ui.add_space(4.0);
            self.tab_strip(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.available_width() < 340.0 {
                    return;
                }
                ui.label(
                    RichText::new(format!(
                        "GT Files  v{} · {}",
                        build_info::APP_VERSION,
                        build_info::BUILD_DATE
                    ))
                    .size(11.5)
                    .color(p.text_tertiary),
                );
            });
        });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let active = self.ctrl.state.active_tab_index();
        let mut switch: Option<usize> = None;
        let mut close: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = self.ctrl.state.tabs();
            for (i, tab) in tabs.iter().enumerate() {
                let is_active = i == active;
                // O separador só aparece entre abas inativas.
                let separator = i + 1 < tabs.len() && i + 1 != active;
                let title = folder_display_name(&tab.current_path);
                let (rect, resp) = tab_button(ui, title, is_active, separator);
                if tabs.len() > 1 && close_button(ui, rect, i, resp.hovered() || is_active) {
                    close = Some(i);
                }
                if resp.middle_clicked() {
                    close = Some(i);
                } else if resp.clicked() {
                    switch = Some(i);
                }
            }
            ui.vertical(|ui| {
                ui.add_space(12.0);
                if fluent::icon_button_small(
                    ui,
                    I::PLUS,
                    shortcut!("Nova aba", "New tab", "T"),
                    28.0,
                )
                .clicked()
                {
                    let path = self.ctrl.state.active_tab().current_path.clone();
                    self.open_tab(path);
                }
            });
        });
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = switch {
            self.switch_tab(i);
        }
    }
}

/// Aba do Windows 11: encostada embaixo, com cantos superiores de 8 px.
fn tab_button(
    ui: &mut egui::Ui,
    title: String,
    active: bool,
    separator: bool,
) -> (Rect, egui::Response) {
    let p = fluent::pal();
    let galley = ui
        .painter()
        .layout_job(text_job(title, egui::FontId::proportional(12.5), p.text));
    let w = (galley.size().x + 70.0).clamp(140.0, 240.0);
    let (slot, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
    let rect = Rect::from_min_max(
        Pos2::new(slot.left(), slot.top() + 8.0),
        slot.right_bottom(),
    );
    if active {
        paint_active_tab(ui.painter(), rect);
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(2.0, 4.0)),
            fluent::cr(fluent::RADIUS_OVERLAY),
            p.subtle,
        );
    } else if separator {
        ui.painter().vline(
            rect.right(),
            (rect.top() + 10.0)..=(rect.bottom() - 10.0),
            Stroke::new(1.0, p.stroke_divider),
        );
    }
    ui.painter().text(
        rect.left_center() + Vec2::new(18.0, 0.0),
        Align2::CENTER_CENTER,
        I::FOLDER,
        fluent::icon_fill_font(15.0),
        fluent::kind_color(IconKind::Folder),
    );
    let text_rect = Rect::from_min_max(
        rect.left_top() + Vec2::new(34.0, 0.0),
        rect.right_bottom() - Vec2::new(30.0, 0.0),
    );
    ui.painter().with_clip_rect(text_rect).galley(
        Pos2::new(text_rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        p.text,
    );
    (rect, resp)
}

/// A aba ativa tem a cor da barra de endereço e "orelhas" côncavas que a fundem com ela.
fn paint_active_tab(painter: &egui::Painter, rect: Rect) {
    let p = fluent::pal();
    painter.rect_filled(
        rect,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        p.layer,
    );
    for (corner_x, sign) in [(rect.left(), -1.0f32), (rect.right(), 1.0f32)] {
        let ear = Rect::from_min_max(
            Pos2::new(corner_x.min(corner_x + sign * 8.0), rect.bottom() - 8.0),
            Pos2::new(corner_x.max(corner_x + sign * 8.0), rect.bottom()),
        );
        painter.rect_filled(ear, 0.0, p.layer);
        painter.circle_filled(
            Pos2::new(corner_x + sign * 8.0, rect.bottom() - 8.0),
            8.0,
            p.bg_base,
        );
    }
}

/// O X da aba, desenhado com o mouse sobre ele ou quando `visible`. Devolve `true` ao ser clicado.
fn close_button(ui: &mut egui::Ui, tab: Rect, i: usize, visible: bool) -> bool {
    let p = fluent::pal();
    let x_rect =
        Rect::from_center_size(tab.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(20.0));
    let x_resp = ui.interact(x_rect, ui.scope_id().with(("tab-x", i)), Sense::click());
    if x_resp.hovered() {
        ui.painter()
            .rect_filled(x_rect, fluent::cr(fluent::RADIUS_CONTROL), p.subtle);
    }
    if visible || x_resp.hovered() {
        ui.painter().text(
            x_rect.center(),
            Align2::CENTER_CENTER,
            I::X,
            fluent::icon_font(11.0),
            p.text_tertiary,
        );
    }
    x_resp.clicked()
}
