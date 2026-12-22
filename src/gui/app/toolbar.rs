//! Abas, barra de endereço, busca rápida e comandos do explorador.
use eframe::egui::{
    self, Align, Align2, CornerRadius, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use std::path::PathBuf;
use std::time::Instant;

use super::{GtApp, Modal, NARROW_W, NetworkForm, Page};
use crate::build_info;
use crate::core::models::build_breadcrumbs;
use crate::fluent::{self, icon as I};

/// Largura livre da linha de endereço a partir da qual o botão do terminal mostra o rótulo.
const TERMINAL_LABEL_MIN_W: f32 = 720.0;
fn terminal_tip() -> &'static str {
    t!(
        "Abrir esta pasta no terminal (Shift+F4)",
        "Open this folder in the terminal (Shift+F4)"
    )
}

impl GtApp {
    /// Linha 1 (Mica): ícone do app + abas, como a barra de título do Explorador do Windows 11.
    pub(super) fn title_strip(&mut self, ui: &mut egui::Ui) {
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

    /// Linha 2 (camada): navegação + barra de endereço + pesquisa.
    pub(super) fn address_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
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
            ui.add_space(fluent::SP_XS);
            // Com espaço, o botão do terminal leva rótulo (um ícone sozinho passava despercebido).
            let term = if ui.available_width() >= TERMINAL_LABEL_MIN_W {
                fluent::tooltip(
                    fluent::button(
                        ui,
                        fluent::BtnKind::Standard,
                        Some(I::TERMINAL_WINDOW),
                        "Terminal",
                    ),
                    terminal_tip(),
                )
            } else {
                fluent::icon_button(ui, I::TERMINAL_WINDOW, terminal_tip())
            };
            if term.clicked() {
                self.open_terminal_here();
            }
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

    /// Desenha uma caixa de texto Fluent (TextBox): preenchimento de controle, traço sutil e
    /// a linha inferior de acento quando focada.
    fn fluent_textbox_frame(ui: &egui::Ui, rect: Rect, focused: bool) {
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

    pub(super) fn edit_address(&mut self) {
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
        let p = fluent::pal();
        let rect = ui.available_rect_before_wrap();
        let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 32.0));
        let rect = rect.translate(Vec2::new(
            0.0,
            (ui.available_height() - 32.0).max(0.0) / 2.0,
        ));
        Self::fluent_textbox_frame(ui, rect, self.address_edit.is_some());
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(8.0, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        if let Some(mut text) = self.address_edit.take() {
            child.label(
                RichText::new(I::FOLDER_OPEN)
                    .font(fluent::icon_font(15.0))
                    .color(fluent::accent().fill),
            );
            let resp = child.add(
                egui::TextEdit::singleline(&mut text)
                    .frame(egui::Frame::NONE)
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
            let enter = resp.lost_focus() && child.input(|i| i.key_pressed(Key::Enter));
            let esc = child.input(|i| i.key_pressed(Key::Escape));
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
            return;
        }

        // Migalhas de pão clicáveis.
        let crumbs = build_breadcrumbs(&self.ctrl.state.active_tab().current_path);
        let mut nav: Option<PathBuf> = None;
        let mut new_tab: Option<PathBuf> = None;
        child.spacing_mut().item_spacing.x = 2.0;
        let icon =
            if self.ctrl.state.active_tab().current_path == crate::platform::paths::home_dir() {
                I::HOUSE
            } else {
                I::FOLDER_OPEN
            };
        child.label(
            RichText::new(icon)
                .font(fluent::icon_font(15.0))
                .color(fluent::accent().fill),
        );
        // Mostra só os últimos segmentos que cabem.
        let max_crumbs = ((rect.width() / 110.0) as usize).max(2);
        let skip = crumbs.len().saturating_sub(max_crumbs);
        if skip > 0 {
            child.label(RichText::new("…").color(p.text_tertiary));
        }
        let last = crumbs.len().saturating_sub(1);
        for (i, c) in crumbs.iter().enumerate().skip(skip) {
            if i > skip || skip > 0 {
                child.label(
                    RichText::new(I::CARET_RIGHT)
                        .font(fluent::icon_font(11.0))
                        .color(p.text_tertiary),
                );
            }
            let is_last = i == last;
            let color = if is_last { p.text } else { p.text_secondary };
            let label = crate::gui::controls::text_job(
                c.name.clone(),
                egui::FontId::proportional(13.0),
                color,
            );
            let r = child.add(
                egui::Button::new(label)
                    .frame(false)
                    .min_size(Vec2::new(0.0, 22.0)),
            );
            if r.clicked() {
                if is_last {
                    self.edit_address();
                } else {
                    nav = Some(c.path.clone());
                }
            }
            Self::drop_target(&mut self.drag, &child, r.rect, &c.path);
            fluent::context_menu(&r, |ui| {
                if fluent::menu_item(
                    ui,
                    Some(I::PLUS),
                    t!("Abrir em nova aba", "Open in new tab"),
                    "",
                )
                .clicked()
                {
                    new_tab = Some(c.path.clone());
                    ui.close();
                }
                if fluent::menu_item(ui, Some(I::COPY), t!("Copiar caminho", "Copy path"), "")
                    .clicked()
                {
                    ui.ctx().copy_text(c.path.to_string_lossy().into_owned());
                    ui.close();
                }
                fluent::divider(ui);
                self.terminal_menu_items(ui, &c.path, "");
            });
        }
        // Clique no espaço vazio entra no modo de edição.
        let rest = child.available_rect_before_wrap();
        let resp = child.allocate_rect(rest, Sense::click());
        if resp.clicked() {
            self.edit_address();
        }
        // Botão direito no espaço vazio da barra: ações sobre a pasta atual.
        fluent::context_menu(&resp, |ui| {
            let current = self.ctrl.state.active_tab().current_path.clone();
            self.terminal_menu_items(ui, &current, "Shift+F4");
            fluent::divider(ui);
            if fluent::menu_item(ui, None, t!("Copiar caminho", "Copy path"), "").clicked() {
                ui.ctx().copy_text(current.to_string_lossy().into_owned());
                ui.close();
            }
            if fluent::menu_item(
                ui,
                None,
                t!("Editar endereço", "Edit address"),
                shortcut!("L"),
            )
            .clicked()
            {
                self.edit_address();
                ui.close();
            }
        });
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

    fn search_box(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
        let focused = ui.memory(|m| m.focused() == Some(egui::Id::unique("gt-search")));
        Self::fluent_textbox_frame(ui, rect, focused);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(8.0, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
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

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let active = self.ctrl.state.active_tab_index();
        let mut switch: Option<usize> = None;
        let mut close: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let tabs = self.ctrl.state.tabs();
            for (i, tab) in tabs.iter().enumerate() {
                let is_active = i == active;
                let galley = ui.painter().layout_job(crate::gui::controls::text_job(
                    crate::core::models::folder_display_name(&tab.current_path),
                    egui::FontId::proportional(12.5),
                    p.text,
                ));
                let w = (galley.size().x + 70.0).clamp(140.0, 240.0);
                let (slot, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
                // Abas do Windows 11: encostadas embaixo, cantos superiores de 8 px; a ativa tem a
                // cor da barra de endereço e "orelhas" côncavas que a fundem com ela.
                let rect = Rect::from_min_max(
                    Pos2::new(slot.left(), slot.top() + 8.0),
                    slot.right_bottom(),
                );
                if is_active {
                    let painter = ui.painter();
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
                } else if resp.hovered() {
                    ui.painter().rect_filled(
                        rect.shrink2(Vec2::new(2.0, 4.0)),
                        fluent::cr(fluent::RADIUS_OVERLAY),
                        p.subtle,
                    );
                } else if i + 1 < tabs.len() && i + 1 != active {
                    // Separador entre abas inativas.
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
                    fluent::kind_color(crate::core::models::IconKind::Folder),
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
                if tabs.len() > 1 {
                    let x_rect = Rect::from_center_size(
                        rect.right_center() - Vec2::new(16.0, 0.0),
                        Vec2::splat(20.0),
                    );
                    let x_resp =
                        ui.interact(x_rect, ui.scope_id().with(("tab-x", i)), Sense::click());
                    if x_resp.hovered() {
                        ui.painter().rect_filled(
                            x_rect,
                            fluent::cr(fluent::RADIUS_CONTROL),
                            p.subtle,
                        );
                    }
                    if resp.hovered() || is_active || x_resp.hovered() {
                        ui.painter().text(
                            x_rect.center(),
                            Align2::CENTER_CENTER,
                            I::X,
                            fluent::icon_font(11.0),
                            p.text_tertiary,
                        );
                    }
                    if x_resp.clicked() {
                        close = Some(i);
                    }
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

    // ───────────────────────────── barra de ferramentas da lista ─────────────────────────────

    /// Linha 3 (camada): barra de comandos no estilo do Explorador do Windows 11.
    pub(super) fn list_toolbar(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let compact = ui.available_width() < 1100.0;
        // Janela estreita: os grupos da barra quebram em linhas (horizontal_wrapped).
        let narrow = ui.available_width() < NARROW_W;
        let layout = if narrow {
            Layout::left_to_right(Align::Center).with_main_wrap(true)
        } else {
            Layout::left_to_right(Align::Center)
        };
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let has_sel = !self.selected.is_empty();
            let new_folder = if compact {
                fluent::icon_button(
                    ui,
                    I::FOLDER_PLUS,
                    shortcut!("Nova pasta", "New folder", "Shift+N"),
                )
            } else {
                fluent::button(
                    ui,
                    fluent::BtnKind::Subtle,
                    Some(I::FOLDER_PLUS),
                    t!("Nova pasta", "New folder"),
                )
            };
            if new_folder.clicked() {
                self.modal = Some(Modal::new_folder());
            }
            fluent::command_separator(ui);
            // Grupo da área de transferência só com ícones, como no Windows 11.
            if fluent::enabled_if(ui, has_sel, |ui| {
                fluent::icon_button(ui, I::SCISSORS, shortcut!("Recortar", "Cut", "X"))
            })
            .clicked()
            {
                self.cut_selection_to_clipboard();
            }
            if fluent::enabled_if(ui, has_sel, |ui| {
                fluent::icon_button(ui, I::COPY, shortcut!("Copiar", "Copy", "C"))
            })
            .clicked()
            {
                self.copy_selection_to_clipboard();
            }
            if fluent::icon_button(ui, I::CLIPBOARD, shortcut!("Colar", "Paste", "V")).clicked() {
                self.paste_into(ui.ctx(), None, false);
            }
            if fluent::enabled_if(ui, self.selected.len() == 1, |ui| {
                fluent::icon_button(ui, I::PENCIL_SIMPLE, t!("Renomear (F2)", "Rename (F2)"))
            })
            .clicked()
            {
                self.begin_rename_selected();
            }
            if fluent::enabled_if(ui, has_sel, |ui| {
                fluent::icon_button(ui, I::TRASH, t!("Excluir (Delete)", "Delete (Delete)"))
            })
            .clicked()
            {
                self.request_delete(false);
            }
            fluent::command_separator(ui);
            let tb =
                |ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool| -> egui::Response {
                    if compact {
                        fluent::enabled_if(ui, enabled, |ui| fluent::icon_button(ui, icon, label))
                    } else {
                        fluent::enabled_if(ui, enabled, |ui| {
                            fluent::button(ui, fluent::BtnKind::Subtle, Some(icon), label)
                        })
                    }
                };
            if tb(ui, I::ARCHIVE, t!("Compactar", "Compress"), has_sel).clicked() {
                let paths = self.selected_paths();
                self.modal = Some(Modal::compress(paths));
            }
            if tb(ui, I::INFO, t!("Propriedades", "Properties"), true).clicked() {
                let paths = self.selected_paths();
                self.open_properties(paths);
            }

            if narrow {
                fluent::command_separator(ui);
                self.command_bar_right(ui, p, compact);
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.command_bar_right(ui, p, compact)
                });
            }
        });
    }

    /// Lado direito da barra de comandos (exibição, pesquisa, operações, configurações).
    fn command_bar_right(&mut self, ui: &mut egui::Ui, p: &fluent::Palette, compact: bool) {
        ui.spacing_mut().item_spacing.x = 2.0;
        if fluent::icon_button(ui, I::GEAR_SIX, shortcut!("Preferências", "Settings", ","))
            .clicked()
        {
            self.page = Page::Settings;
        }
        let running = self.ctrl.state.active_operation_count();
        let ops_resp = fluent::icon_toggle(
            ui,
            I::STACK,
            t!("Operações em andamento", "Operations in progress"),
            self.ops_open,
        );
        if running > 0 {
            let c = ops_resp.rect.right_top() + Vec2::new(-5.0, 5.0);
            ui.painter().circle_filled(c, 7.0, fluent::accent().fill);
            ui.painter().text(
                c,
                Align2::CENTER_CENTER,
                running.to_string(),
                egui::FontId::proportional(9.5),
                fluent::accent().on_accent,
            );
        }
        if ops_resp.clicked() {
            self.ops_open = !self.ops_open;
            self.ops_auto_close = None;
        }
        let details = if compact {
            fluent::icon_toggle(
                ui,
                I::SIDEBAR_SIMPLE,
                t!("Painel de detalhes", "Details pane"),
                self.show_details,
            )
        } else {
            let r = fluent::button(
                ui,
                fluent::BtnKind::Subtle,
                Some(I::SIDEBAR_SIMPLE),
                t!("Detalhes", "Details"),
            );
            if self.show_details {
                ui.painter()
                    .rect_filled(r.rect, fluent::cr(fluent::RADIUS_CONTROL), p.subtle);
            }
            r
        };
        if details.clicked() {
            self.show_details = !self.show_details;
        }
        fluent::command_separator(ui);
        let hidden = self.ctrl.state.show_hidden;
        if fluent::icon_toggle(
            ui,
            if hidden { I::EYE } else { I::EYE_SLASH },
            if cfg!(target_os = "macos") {
                shortcut!("Mostrar ocultos", "Show hidden files", "Shift+.")
            } else {
                shortcut!("Mostrar ocultos", "Show hidden files", "H")
            },
            hidden,
        )
        .clicked()
        {
            self.set_show_hidden(!hidden);
        }
        let sub = self.ctrl.state.settings.search_subfolders;
        if fluent::icon_toggle(
            ui,
            I::TREE_STRUCTURE,
            t!(
                "Pesquisar também nas subpastas",
                "Also search in subfolders"
            ),
            sub,
        )
        .clicked()
        {
            self.ctrl.set_search_subfolders(!sub);
            self.ctrl.state.save_settings();
        }
        if fluent::icon_button(
            ui,
            I::FUNNEL,
            shortcut!("Pesquisa avançada", "Advanced search", "Shift+F"),
        )
        .clicked()
        {
            self.page = Page::Search;
        }
        let (loading, searching, adv) = {
            let st = &self.ctrl.state;
            (
                st.is_loading,
                st.is_searching,
                st.active_tab().active_search_request.is_some(),
            )
        };
        if loading || searching {
            ui.add_space(4.0);
            ui.add(egui::Spinner::new().size(15.0).color(fluent::accent().fill));
            if searching
                && fluent::button(
                    ui,
                    fluent::BtnKind::Standard,
                    Some(I::STOP),
                    t!("Parar", "Stop"),
                )
                .clicked()
            {
                self.ctrl.cancel_search();
            }
        }
        if adv {
            if fluent::button(
                ui,
                fluent::BtnKind::Standard,
                Some(I::X),
                t!("Sair da pesquisa", "Exit search"),
            )
            .clicked()
            {
                self.exit_search();
            }
            if fluent::button(
                ui,
                fluent::BtnKind::Standard,
                Some(I::ROWS),
                t!("Resultados", "Results"),
            )
            .clicked()
            {
                self.page = Page::Search;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use egui::Modifiers;

    #[test]
    fn endereco_seleciona_caminho_e_enter_envia_pesquisa() {
        let ctx = egui::Context::default();
        let mut app = GtApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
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
