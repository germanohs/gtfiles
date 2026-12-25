//! Aviso de pasta vazia, de carregamento e de pesquisa sem resultado.
use eframe::egui::{self, Align2, Pos2, Sense, Vec2};

use crate::fluent::{self, icon as I};
use crate::gui::app::GtApp;

impl GtApp {
    pub(super) fn empty_state(&mut self, ui: &mut egui::Ui) {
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
            paint_spinner(ui, c, icon);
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
}

fn paint_spinner(ui: &egui::Ui, center: Pos2, icon: &str) {
    let t = ui.input(|i| i.time) as f32;
    let rot = egui::emath::Rot2::from_angle(t * 4.0);
    let galley = ui.painter().layout_no_wrap(
        icon.to_string(),
        fluent::icon_font(44.0),
        fluent::accent().fill,
    );
    let size = galley.size();
    let pos = center - rot * (size / 2.0);
    ui.painter().add(
        egui::epaint::TextShape::new(pos, galley, fluent::accent().fill).with_angle(rot.angle()),
    );
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
}
