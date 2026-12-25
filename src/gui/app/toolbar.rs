//! Barra de comandos da lista. As abas e a linha de endereço ficam nos submódulos.
mod address;
mod tabs;

use eframe::egui::{self, Align, Align2, Layout, Vec2};

use super::{GtApp, Modal, NARROW_W, Page};
use crate::fluent::{self, icon as I};

impl GtApp {
    /// Linha 3 (camada): barra de comandos no estilo do Explorador do Windows 11.
    pub(super) fn list_toolbar(&mut self, ui: &mut egui::Ui) {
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
            self.new_folder_command(ui, compact);
            fluent::command_separator(ui);
            self.selection_commands(ui);
            fluent::command_separator(ui);
            self.item_commands(ui, compact);
            if narrow {
                fluent::command_separator(ui);
                self.command_bar_right(ui, compact);
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.command_bar_right(ui, compact)
                });
            }
        });
    }

    fn new_folder_command(&mut self, ui: &mut egui::Ui, compact: bool) {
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
    }

    /// Área de transferência, renomear e excluir: só com ícones, como no Windows 11.
    fn selection_commands(&mut self, ui: &mut egui::Ui) {
        let has_sel = !self.selected.is_empty();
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
    }

    fn item_commands(&mut self, ui: &mut egui::Ui, compact: bool) {
        let command = |ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool| {
            fluent::enabled_if(ui, enabled, |ui| {
                if compact {
                    fluent::icon_button(ui, icon, label)
                } else {
                    fluent::button(ui, fluent::BtnKind::Subtle, Some(icon), label)
                }
            })
            .clicked()
        };
        let has_sel = !self.selected.is_empty();
        if command(ui, I::ARCHIVE, t!("Compactar", "Compress"), has_sel) {
            let paths = self.selected_paths();
            self.modal = Some(Modal::compress(paths));
        }
        if command(ui, I::INFO, t!("Propriedades", "Properties"), true) {
            let paths = self.selected_paths();
            self.open_properties(paths);
        }
    }

    /// Lado direito da barra de comandos (exibição, pesquisa, operações, configurações).
    fn command_bar_right(&mut self, ui: &mut egui::Ui, compact: bool) {
        ui.spacing_mut().item_spacing.x = 2.0;
        if fluent::icon_button(ui, I::GEAR_SIX, shortcut!("Preferências", "Settings", ","))
            .clicked()
        {
            self.page = Page::Settings;
        }
        self.operations_toggle(ui);
        self.details_toggle(ui, compact);
        fluent::command_separator(ui);
        self.view_toggles(ui);
        self.search_status(ui);
    }

    fn operations_toggle(&mut self, ui: &mut egui::Ui) {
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
    }

    fn details_toggle(&mut self, ui: &mut egui::Ui, compact: bool) {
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
                ui.painter().rect_filled(
                    r.rect,
                    fluent::cr(fluent::RADIUS_CONTROL),
                    fluent::pal().subtle,
                );
            }
            r
        };
        if details.clicked() {
            self.show_details = !self.show_details;
        }
    }

    /// Itens ocultos, busca nas subpastas e pesquisa avançada.
    fn view_toggles(&mut self, ui: &mut egui::Ui) {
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
    }

    /// Andamento da leitura ou da busca e a saída do modo de pesquisa.
    fn search_status(&mut self, ui: &mut egui::Ui) {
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
