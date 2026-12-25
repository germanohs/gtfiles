//! Painel de detalhes: item selecionado, seleção múltipla ou a pasta atual.
mod preview;

use eframe::egui::{self, Color32, Margin, RichText, Stroke};

pub(super) use self::preview::ItemPreview;
use super::GtApp;
use crate::app::state::AppState;
use crate::build_info;
use crate::core::models::{
    ExplorerItem, IconKind, folder_display_name, format_datetime_full, format_integer, format_size,
};
use crate::fluent::{self, icon as I};
use crate::gui::background::Request;
use crate::gui::controls::text_job;

const TITLE_SIZE: f32 = 15.0;

/// O que o usuário pediu nos botões do painel.
enum Action {
    Open,
    Properties,
}

impl GtApp {
    pub(super) fn details_panel(&mut self, ui: &mut egui::Ui, dirs: usize, bytes: u64) {
        let count = self.selected.len();
        let mut action = None;
        if count != 1 {
            self.preview = None;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.0);
                let st = &self.ctrl.state;
                let first = self.selected.first().and_then(|&i| st.all_items.get(i));
                if count == 1
                    && let Some(it) = first
                {
                    action = item_details(ui, it, &mut self.preview, st.load_version);
                } else if count > 1 {
                    action = selection_details(ui, count, dirs, bytes);
                } else {
                    folder_details(ui, st);
                }
                ui.add_space(16.0);
                fluent::divider(ui);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("GT Files {}", build_info::version_line()))
                        .size(10.5)
                        .color(fluent::pal().text_tertiary),
                );
            });
        match action {
            Some(Action::Open) => self.open_selected(),
            Some(Action::Properties) => self.open_properties(self.selected_paths()),
            None => {}
        }
    }
}

/// Ícone grande com o nome e, quando houver, o tipo.
fn heading(
    ui: &mut egui::Ui,
    icon: &str,
    color: Color32,
    title: impl Into<egui::WidgetText>,
    kind: Option<&str>,
) {
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        fluent::icon_badge(ui, icon, color, 72.0);
        ui.add_space(8.0);
        ui.add(egui::Label::new(title).wrap());
        if let Some(kind) = kind {
            ui.label(
                RichText::new(kind)
                    .size(12.0)
                    .color(fluent::pal().text_tertiary),
            );
        }
    });
    ui.add_space(12.0);
}

fn item_details(
    ui: &mut egui::Ui,
    it: &ExplorerItem,
    preview: &mut Option<ItemPreview>,
    load_version: u64,
) -> Option<Action> {
    let p = fluent::pal();
    let (icon, color) = fluent::item_icon(it);
    let name = text_job(it.name.clone(), fluent::semibold_font(TITLE_SIZE), p.text);
    heading(ui, icon, color, name, Some(&it.type_label()));
    fluent::divider(ui);
    ui.add_space(8.0);
    if !it.is_directory {
        let size = format!(
            "{} ({} bytes)",
            format_size(it.size),
            format_integer(it.size)
        );
        fluent::kv_row(ui, t!("Tamanho", "Size"), &size);
    }
    fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
    fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
    if it.accessed.is_some() {
        fluent::kv_row(
            ui,
            t!("Acessado", "Accessed"),
            &format_datetime_full(it.accessed),
        );
    }
    fluent::kv_row(ui, t!("Local", "Location"), &it.location());
    let data = match ItemPreview::update(preview, ui.ctx(), load_version, it) {
        Some(Request::Done(Ok(data))) => Some(data),
        Some(Request::Done(Err(error))) => {
            ui.colored_label(p.caution, error);
            None
        }
        _ => None,
    };
    if let Some(target) = data.and_then(|data| data.target.as_deref()) {
        fluent::kv_row(ui, t!("Aponta para", "Points to"), target);
    }
    if let Some(cm) = &it.content_matches {
        let lines = format_integer(cm.matching_lines);
        fluent::kv_row(
            ui,
            t!("Ocorrências", "Matches"),
            &tf!("{} linha(s)", "{} line(s)", lines),
        );
    }
    ui.add_space(10.0);
    let action = item_buttons(ui, it.is_directory);
    if let Some(text) = data.and_then(|data| data.text.as_deref()) {
        preview_box(ui, text);
    }
    action
}

fn item_buttons(ui: &mut egui::Ui, is_directory: bool) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let icon = if is_directory {
            I::FOLDER_OPEN
        } else {
            I::ARROW_SQUARE_OUT
        };
        if fluent::button(
            ui,
            fluent::BtnKind::Standard,
            Some(icon),
            t!("Abrir", "Open"),
        )
        .clicked()
        {
            action = Some(Action::Open);
        }
        if fluent::button(
            ui,
            fluent::BtnKind::Standard,
            Some(I::INFO),
            t!("Propriedades", "Properties"),
        )
        .clicked()
        {
            action = Some(Action::Properties);
        }
    });
    action
}

fn preview_box(ui: &mut egui::Ui, text: &str) {
    let p = fluent::pal();
    ui.add_space(10.0);
    ui.label(fluent::body_strong(t!("Prévia", "Preview")));
    egui::Frame::NONE
        .fill(p.control_input_active)
        .stroke(Stroke::new(1.0, p.stroke_divider))
        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            let text = RichText::new(text)
                .monospace()
                .size(11.0)
                .color(p.text_secondary);
            ui.add(egui::Label::new(text).wrap());
        });
}

fn selection_details(ui: &mut egui::Ui, count: usize, dirs: usize, bytes: u64) -> Option<Action> {
    let title = tf!(
        "{} itens selecionados",
        "{} items selected",
        format_integer(count as u64)
    );
    let title = RichText::new(title).font(fluent::semibold_font(TITLE_SIZE));
    heading(ui, I::STACK, fluent::accent().fill, title, None);
    let files = count.saturating_sub(dirs);
    fluent::kv_row(ui, t!("Pastas", "Folders"), &format_integer(dirs as u64));
    fluent::kv_row(ui, t!("Arquivos", "Files"), &format_integer(files as u64));
    fluent::kv_row(
        ui,
        t!("Tamanho", "Size"),
        &tf!(
            "{} (sem subpastas)",
            "{} (without subfolders)",
            format_size(bytes)
        ),
    );
    ui.add_space(10.0);
    fluent::button(
        ui,
        fluent::BtnKind::Standard,
        Some(I::INFO),
        t!(
            "Calcular total (Propriedades)",
            "Calculate total (Properties)"
        ),
    )
    .clicked()
    .then_some(Action::Properties)
}

/// Nada selecionado: resumo da pasta atual.
fn folder_details(ui: &mut egui::Ui, st: &AppState) {
    let folder = &st.active_tab().current_path;
    let title = RichText::new(folder_display_name(folder)).font(fluent::semibold_font(TITLE_SIZE));
    heading(
        ui,
        I::FOLDER_OPEN,
        fluent::kind_color(IconKind::Folder),
        title,
        Some(t!("Pasta atual", "Current folder")),
    );
    fluent::kv_row(ui, t!("Caminho", "Path"), &folder.to_string_lossy());
    fluent::kv_row(
        ui,
        t!("Pastas", "Folders"),
        &format_integer(st.dir_count as u64),
    );
    fluent::kv_row(
        ui,
        t!("Arquivos", "Files"),
        &format_integer(st.file_count as u64),
    );
    fluent::kv_row(
        ui,
        t!("Tamanho", "Size"),
        &tf!(
            "{} (nível atual)",
            "{} (current level)",
            format_size(st.visible_bytes)
        ),
    );
    ui.add_space(10.0);
    let hint = t!(
        "Selecione um item para ver detalhes. Alt+Enter abre Propriedades com o cálculo completo em \
         paralelo.",
        "Select an item to see its details. Alt+Enter opens Properties with the full parallel \
         calculation."
    );
    ui.label(
        RichText::new(hint)
            .size(11.5)
            .color(fluent::pal().text_tertiary),
    );
}
