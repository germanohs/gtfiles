//! Elementos em comum entre os controles personalizados do explorador.
use crate::fluent::{self, icon as I};
use eframe::egui::{
    self, Pos2, Rect, Vec2,
    text::{CCursor, CCursorRange},
};

pub(super) fn focus_and_select_all(resp: &egui::Response, text: &str) {
    resp.request_focus();
    let mut state = egui::TextEdit::load_state(&resp.ctx, resp.id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(text.chars().count()),
    )));
    state.store(&resp.ctx, resp.id);
    resp.ctx.request_repaint();
}

pub(super) fn volume_icon(volume: &crate::platform::StorageVolume) -> &'static str {
    if volume.is_encrypted {
        I::LOCK
    } else if volume.is_removable {
        I::USB
    } else {
        I::HARD_DRIVE
    }
}

pub(super) fn paint_row_background(
    ui: &egui::Ui,
    rect: Rect,
    active: bool,
    hovered: bool,
    pill_h: f32,
) {
    if active || hovered {
        ui.painter().rect_filled(
            rect,
            fluent::cr(fluent::RADIUS_CONTROL),
            fluent::pal().subtle,
        );
    }
    if active {
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + 1.5, rect.center().y),
            Vec2::new(3.0, pill_h),
        );
        ui.painter()
            .rect_filled(bar, fluent::cr(2), fluent::accent().fill);
    }
}
