//! Linha de endereço: navegação, terminal, caminho e busca rápida.
use eframe::egui::{
    self, Align, CornerRadius, Key, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use std::path::PathBuf;
use std::time::Instant;

use crate::core::models::{Crumb, build_breadcrumbs};
use crate::fluent::{self, icon as I};
use crate::gui::app::{GtApp, NetworkForm};
use crate::gui::controls::menu_choice;

/// Largura livre da linha de endereço a partir da qual o botão do terminal mostra o rótulo.
const TERMINAL_LABEL_MIN_W: f32 = 720.0;

impl GtApp {
    /// Linha 2 (camada): navegação + barra de endereço + pesquisa.
    pub(in crate::gui::app) fn address_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            self.navigation_buttons(ui);
            ui.add_space(fluent::SP_XS);
            self.terminal_button(ui);
            ui.add_space(8.0);
            // Retângulos explícitos: endereço ocupa o resto, pesquisa à direita (como no Windows 11).
            let full = ui.available_rect_before_wrap();
            // Janela estreita: a busca some e o endereço ocupa a linha toda.
            let search_w = if full.width() < 520.0 {
                0.0
            } else {
                (full.width() * 0.28).clamp(180.0, 340.0)
            };
            let addr_rect = Rect::from_min_max(
                full.min,
                Pos2::new(full.right() - search_w - 10.0, full.bottom()),
            );
            let search_rect =
                Rect::from_min_max(Pos2::new(full.right() - search_w, full.top()), full.max);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(addr_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| self.address_bar(ui),
            );
            if search_w > 0.0 {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(search_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| self.search_box(ui),
                );
            }
            ui.allocate_rect(full, Sense::hover());
        });
    }

    fn navigation_buttons(&mut self, ui: &mut egui::Ui) {
        let tab = self.ctrl.state.active_tab();
        let can_back = !tab.back_stack.is_empty();
        let can_fwd = !tab.forward_stack.is_empty();
        let can_up = tab.current_path.parent().is_some();
        if fluent::enabled_if(ui, can_back, |ui| {
            fluent::icon_button(ui, I::ARROW_LEFT, t!("Voltar (Alt+←)", "Back (Alt+←)"))
        })
        .clicked()
        {
            self.nav_back();
        }
        if fluent::enabled_if(ui, can_fwd, |ui| {
            fluent::icon_button(ui, I::ARROW_RIGHT, t!("Avançar (Alt+→)", "Forward (Alt+→)"))
        })
        .clicked()
        {
            self.nav_forward();
        }
        if fluent::enabled_if(ui, can_up, |ui| {
            fluent::icon_button(
                ui,
                I::ARROW_UP,
                t!("Pasta acima (Alt+↑)", "Up one folder (Alt+↑)"),
            )
        })
        .clicked()
        {
            self.nav_up();
        }
        if fluent::icon_button(ui, I::ARROW_CLOCKWISE, t!("Atualizar (F5)", "Refresh (F5)"))
            .clicked()
        {
            self.reload_keep_selection();
        }
    }

    fn terminal_button(&mut self, ui: &mut egui::Ui) {
        let tip = t!(
            "Abrir esta pasta no terminal (Shift+F4)",
            "Open this folder in the terminal (Shift+F4)"
        );
        // Com espaço, o botão do terminal leva rótulo (um ícone sozinho passava despercebido).
        let term = if ui.available_width() >= TERMINAL_LABEL_MIN_W {
            fluent::tooltip(
                fluent::button(
                    ui,
                    fluent::BtnKind::Standard,
                    Some(I::TERMINAL_WINDOW),
                    "Terminal",
                ),
                tip,
            )
        } else {
            fluent::icon_button(ui, I::TERMINAL_WINDOW, tip)
        };
        if term.clicked() {
            self.open_terminal_here();
        }
    }

    pub(in crate::gui::app) fn edit_address(&mut self) {
        self.address_edit = Some(
            self.ctrl
                .state
                .active_tab()
                .current_path
                .to_string_lossy()
                .into_owned(),
        );
        self.focus_address = true;
    }

    fn address_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 32.0));
        let rect = rect.translate(Vec2::new(
            0.0,
            (ui.available_height() - 32.0).max(0.0) / 2.0,
        ));
        textbox_frame(ui, rect, self.address_edit.is_some());
        let mut row = textbox_row(ui, rect);
        match self.address_edit.take() {
            Some(text) => self.address_editor(&mut row, text),
            None => self.breadcrumbs(&mut row, rect.width()),
        }
    }

    fn address_editor(&mut self, ui: &mut egui::Ui, mut text: String) {
        ui.label(
            RichText::new(I::FOLDER_OPEN)
                .font(fluent::icon_font(15.0))
                .color(fluent::accent().fill),
        );
        let resp = ui.add(
            egui::TextEdit::singleline(&mut text)
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(f32::INFINITY)
                .hint_text(if cfg!(target_os = "macos") {
                    t!(
                        "Caminho, ~/pasta, smb://servidor/pasta",
                        "Path, ~/folder, smb://server/folder"
                    )
                } else {
                    t!(
                        "Caminho, ~/pasta, smb://servidor/pasta, sftp://…",
                        "Path, ~/folder, smb://server/folder, sftp://…"
                    )
                }),
        );
        if std::mem::take(&mut self.focus_address) {
            crate::gui::controls::focus_and_select_all(&resp, &text);
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let esc = ui.input(|i| i.key_pressed(Key::Escape));
        if enter {
            if let Some(req) = self.ctrl.navigate_address(&text) {
                self.network = Some(NetworkForm::from_request(&req));
                self.address_edit = None;
            } else if !text.trim().is_empty() {
                self.submitted_address = Some((self.ctrl.state.load_version, text));
                self.after_navigation();
            }
        } else if esc || resp.lost_focus() {
            // fecha edição
        } else {
            self.address_edit = Some(text);
        }
    }

    /// Pastas clicáveis do caminho atual. O espaço vazio depois delas abre a edição.
    fn breadcrumbs(&mut self, ui: &mut egui::Ui, width: f32) {
        let p = fluent::pal();
        let crumbs = build_breadcrumbs(&self.ctrl.state.active_tab().current_path);
        let mut nav: Option<PathBuf> = None;
        let mut new_tab: Option<PathBuf> = None;
        ui.spacing_mut().item_spacing.x = 2.0;
        let icon =
            if self.ctrl.state.active_tab().current_path == crate::platform::paths::home_dir() {
                I::HOUSE
            } else {
                I::FOLDER_OPEN
            };
        ui.label(
            RichText::new(icon)
                .font(fluent::icon_font(15.0))
                .color(fluent::accent().fill),
        );
        // Mostra só os últimos segmentos que cabem.
        let max_crumbs = ((width / 110.0) as usize).max(2);
        let skip = crumbs.len().saturating_sub(max_crumbs);
        if skip > 0 {
            ui.label(RichText::new("…").color(p.text_tertiary));
        }
        let last = crumbs.len().saturating_sub(1);
        for (i, c) in crumbs.iter().enumerate().skip(skip) {
            if i > skip || skip > 0 {
                ui.label(
                    RichText::new(I::CARET_RIGHT)
                        .font(fluent::icon_font(11.0))
                        .color(p.text_tertiary),
                );
            }
            self.crumb(ui, c, i == last, &mut nav, &mut new_tab);
        }
        // Clique no espaço vazio entra no modo de edição.
        let rest = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rest, Sense::click());
        if resp.clicked() {
            self.edit_address();
        }
        self.address_menu(&resp);
        resp.on_hover_text(shortcut!(
            "Clique para digitar um endereço",
            "Click to type an address",
            "L"
        ));
        if let Some(path) = nav {
            self.navigate(path);
        }
        if let Some(path) = new_tab {
            self.open_tab(path);
        }
    }

    fn crumb(
        &mut self,
        ui: &mut egui::Ui,
        c: &Crumb,
        is_last: bool,
        nav: &mut Option<PathBuf>,
        new_tab: &mut Option<PathBuf>,
    ) {
        let p = fluent::pal();
        let color = if is_last { p.text } else { p.text_secondary };
        let label =
            crate::gui::controls::text_job(c.name.clone(), egui::FontId::proportional(13.0), color);
        let r = ui.add(
            egui::Button::new(label)
                .frame(false)
                .min_size(Vec2::new(0.0, 22.0)),
        );
        if r.clicked() {
            if is_last {
                self.edit_address();
            } else {
                *nav = Some(c.path.clone());
            }
        }
        Self::drop_target(&mut self.drag, ui, r.rect, &c.path);
        fluent::context_menu(&r, |ui| {
            if menu_choice(
                ui,
                Some(I::PLUS),
                t!("Abrir em nova aba", "Open in new tab"),
                "",
            ) {
                *new_tab = Some(c.path.clone());
            }
            if menu_choice(ui, Some(I::COPY), t!("Copiar caminho", "Copy path"), "") {
                ui.ctx().copy_text(c.path.to_string_lossy().into_owned());
            }
            fluent::divider(ui);
            self.terminal_menu_items(ui, &c.path, "");
        });
    }

    /// Botão direito no espaço vazio da barra: ações sobre a pasta atual.
    fn address_menu(&mut self, resp: &egui::Response) {
        fluent::context_menu(resp, |ui| {
            let current = self.ctrl.state.active_tab().current_path.clone();
            self.terminal_menu_items(ui, &current, "Shift+F4");
            fluent::divider(ui);
            if menu_choice(ui, None, t!("Copiar caminho", "Copy path"), "") {
                ui.ctx().copy_text(current.to_string_lossy().into_owned());
            }
            if menu_choice(
                ui,
                None,
                t!("Editar endereço", "Edit address"),
                shortcut!("L"),
            ) {
                self.edit_address();
            }
        });
    }

    fn search_box(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
        let focused = ui.memory(|m| m.focused() == Some(egui::Id::unique("gt-search")));
        textbox_frame(ui, rect, focused);
        let mut child = textbox_row(ui, rect);
        child.label(
            RichText::new(I::MAGNIFYING_GLASS)
                .font(fluent::icon_font(15.0))
                .color(p.text_tertiary),
        );
        let busy = self.ctrl.state.is_searching
            || (self.ctrl.state.is_loading && !self.search_input.is_empty());
        let clear_w = if self.search_input.is_empty() {
            0.0
        } else {
            22.0
        };
        let resp = child.add(
            egui::TextEdit::singleline(&mut self.search_input)
                .id(egui::Id::unique("gt-search"))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(child.available_width() - clear_w)
                .hint_text(if self.ctrl.state.settings.search_subfolders {
                    t!(
                        "Buscar nesta pasta e subpastas",
                        "Search this folder and subfolders"
                    )
                } else {
                    t!("Filtrar nesta pasta", "Filter this folder")
                }),
        );
        if self.focus_search {
            resp.request_focus();
            self.focus_search = false;
        }
        if resp.changed() {
            self.search_debounce = Some(Instant::now());
        }
        if resp.lost_focus() && child.input(|i| i.key_pressed(Key::Enter)) {
            self.search_debounce = None;
            self.apply_search_input();
        }
        if !self.search_input.is_empty() {
            let icon = if busy { I::CIRCLE_NOTCH } else { I::X };
            if fluent::icon_button_small(
                &mut child,
                icon,
                t!("Limpar pesquisa", "Clear search"),
                22.0,
            )
            .clicked()
            {
                self.exit_search();
            }
        }
    }
}

/// Desenha uma caixa de texto Fluent (TextBox): preenchimento de controle, traço sutil e
/// a linha inferior de acento quando focada.
fn textbox_frame(ui: &egui::Ui, rect: Rect, focused: bool) {
    let p = fluent::pal();
    let fill = if focused {
        p.control_input_active
    } else {
        p.control
    };
    ui.painter().rect(
        rect,
        fluent::cr(fluent::RADIUS_CONTROL),
        fill,
        Stroke::new(1.0, p.stroke_divider),
        StrokeKind::Inside,
    );
    let line_h = if focused { 2.0 } else { 1.0 };
    let color = if focused {
        fluent::accent().fill
    } else {
        fluent::fade(p.text, if p.dark { 0.55 } else { 0.45 })
    };
    let bottom = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.bottom() - line_h),
        Pos2::new(rect.right() - 1.0, rect.bottom()),
    );
    ui.painter().rect_filled(
        bottom,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 4,
            se: 4,
        },
        color,
    );
}

/// Linha de conteúdo dentro da caixa de `textbox_frame`.
fn textbox_row(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::gui::pages::Page;
    use egui::Modifiers;

    #[test]
    fn endereco_seleciona_caminho_e_enter_envia_pesquisa() {
        let ctx = egui::Context::default();
        let mut app = GtApp::from_state(
            &eframe::CreationContext::_new_kittest(ctx.clone()),
            crate::app::state::AppState::new(),
        );
        let dir = tempfile::tempdir().unwrap();
        app.ctrl.state.active_tab_mut().current_path = dir.path().join("Ação 🗂");
        let frame = |app: &mut GtApp, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    fluent::begin(ui);
                    if app.page == Page::Search {
                        app.search_page(ui);
                    } else {
                        app.address_bar(ui);
                    }
                },
            );
            output.textures_delta.clear();
        };
        let click = |pos| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        frame(&mut app, vec![]);
        frame(&mut app, click(egui::pos2(1180.0, 400.0)));
        frame(&mut app, vec![]);
        frame(&mut app, vec![egui::Event::Text("novo".into())]);
        assert_eq!(app.address_edit.as_deref(), Some("novo"));
        app.page = Page::Search;
        app.ctrl.state.active_tab_mut().current_path = dir.path().to_path_buf();
        frame(&mut app, vec![]);
        frame(&mut app, click(egui::pos2(130.0, 155.0)));
        assert!(ctx.text_edit_focused());
        app.adv_search.name = "*.rs".into();
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.ctrl.state.is_searching);
    }
}
