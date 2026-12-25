//! Página Configurações: cada grupo é uma função e tudo vale na hora.
mod performance;
mod window;

use eframe::egui;
use std::path::Path;

use super::FIELD_W;
use crate::core::settings::{
    ConfigLocation, ExplorerSettings, FILE_ROW_HEIGHT_OPTIONS, Language, TERMINAL_MENU, ThemeMode,
    sidebar_groups, terminal_menu_label,
};
use crate::fluent::{icon as I, *};
use crate::gui::app::GtApp;
use crate::gui::controls::choice;

/// Largura das listas de opções com texto.
const CHOICE_W: f32 = 260.0;

/// O que mudou neste quadro, aplicado depois de desenhar a página.
#[derive(Default)]
struct Changes {
    /// Alguma preferência mudou: gravar.
    save: bool,
    theme: bool,
    details_panel: bool,
    subfolders: bool,
    sidebar_groups: bool,
    kwin_rule: bool,
}

impl GtApp {
    pub fn settings_page(&mut self, ui: &mut egui::Ui) {
        self.poll_kwin_rule();
        let mut changes = Changes::default();
        page(ui, t!("Configurações", "Settings"), |ui| {
            let s = &mut self.ctrl.state.settings;
            appearance(ui, s, &mut changes);
            details_panel(ui, s, &mut changes);
            if crate::app::update_check::SUPPORTED {
                updates(ui, s, &mut changes);
            }
            list_columns(ui, s, &mut changes);
            if let Some(rule) = &self.kwin_rule
                && cfg!(target_os = "linux")
            {
                window::group(
                    ui,
                    s,
                    rule,
                    self.on_x11,
                    &mut self.kwin_message,
                    &mut changes,
                );
            }
            performance::group(ui, s, self.threads, &mut changes);
            search(ui, s, &mut changes);
            sidebar_start(ui, s, &mut changes);
            terminal_menu(ui, s, &mut changes);
            config_file(ui, s, &self.ctrl.state.config_path, &mut changes);
        });
        self.apply_changes(ui.ctx(), changes);
    }

    /// Configurações têm efeito imediato (padrão WinUI): salvam a cada mudança.
    fn apply_changes(&mut self, ctx: &egui::Context, changes: Changes) {
        if changes.theme {
            self.apply_theme(ctx, self.ctrl.state.settings.theme_mode);
        }
        if changes.sidebar_groups {
            self.apply_sidebar_start_state();
        }
        if changes.details_panel {
            self.show_details = self.ctrl.state.settings.show_details_panel;
        }
        if changes.subfolders && !self.ctrl.state.active_tab().search_text.is_empty() {
            self.ctrl.reload();
        }
        if changes.save {
            self.ctrl.state.save_settings();
        }
        if changes.kwin_rule {
            self.request_kwin_rule(ctx);
        }
    }
}

/// Cartão com um interruptor. Devolve `true` quando ele muda.
fn toggle_card(
    ui: &mut egui::Ui,
    icon: &str,
    title: &str,
    description: &str,
    on: &mut bool,
) -> bool {
    settings_card(ui, Some(icon), title, description, |ui| {
        toggle_switch(ui, on).changed()
    })
}

/// Põe ou tira `key` de uma lista das preferências.
fn set_member(list: &mut Vec<String>, key: &str, present: bool) {
    list.retain(|k| k != key);
    if present {
        list.push(key.to_string());
    }
}

fn appearance(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    settings_group(ui, t!("Aparência", "Appearance"), |ui| {
        settings_card(
            ui,
            Some(icon::PALETTE),
            t!("Tema do aplicativo", "App theme"),
            t!(
                "Claro, escuro ou o mesmo do sistema.",
                "Light, dark or the same as the system."
            ),
            |ui| {
                let modes = [
                    (ThemeMode::Light, t!("Claro", "Light")),
                    (ThemeMode::Dark, t!("Escuro", "Dark")),
                    (
                        ThemeMode::System,
                        t!("Usar configuração do sistema", "Use system setting"),
                    ),
                ];
                if choice(ui, "tema", &mut s.theme_mode, &modes, CHOICE_W) {
                    changes.theme = true;
                    changes.save = true;
                }
            },
        );
        settings_card(
            ui,
            Some(icon::GLOBE),
            t!("Idioma", "Language"),
            t!(
                "Português, inglês ou o mesmo do sistema.",
                "Portuguese, English or the same as the system."
            ),
            |ui| {
                // Cada língua aparece com o próprio nome, seja qual for a língua ativa.
                let languages = [
                    (Language::Portuguese, "Português"),
                    (Language::English, "English"),
                    (
                        Language::System,
                        t!("Usar idioma do sistema", "Use system language"),
                    ),
                ];
                if choice(ui, "idioma", &mut s.language, &languages, CHOICE_W) {
                    crate::i18n::set(s.language.lang());
                    ui.ctx().request_repaint();
                    changes.save = true;
                }
            },
        );
        settings_card(
            ui,
            Some(icon::LIST),
            t!("Altura das linhas", "Row height"),
            t!("Lista de arquivos.", "File list."),
            |ui| {
                let heights: Vec<_> = FILE_ROW_HEIGHT_OPTIONS
                    .iter()
                    .map(|&h| (h, format!("{h} px")))
                    .collect();
                changes.save |= choice(ui, "row-h", &mut s.file_row_height, &heights, 120.0);
            },
        );
    });
}

fn details_panel(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    settings_group(ui, t!("Painel de detalhes", "Details pane"), |ui| {
        if toggle_card(
            ui,
            I::SIDEBAR_SIMPLE,
            t!(
                "Mostrar detalhes do arquivo ou pasta",
                "Show details of the file or folder"
            ),
            t!(
                "Painel à direita da lista com as informações do item selecionado. Aparece em janelas largas.",
                "Pane to the right of the list with information about the selected item. Shown in wide windows."
            ),
            &mut s.show_details_panel,
        ) {
            changes.details_panel = true;
            changes.save = true;
        }
    });
}

fn updates(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    settings_group(ui, t!("Atualizações", "Updates"), |ui| {
        changes.save |= toggle_card(
            ui,
            I::DOWNLOAD_SIMPLE,
            t!(
                "Procurar versão nova ao abrir",
                "Check for a new version on startup"
            ),
            t!(
                "Consulta as releases no GitHub e mostra na barra de status um link para baixar.",
                "Checks the GitHub releases and shows a download link in the status bar."
            ),
            &mut s.check_updates,
        );
    });
}

fn list_columns(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let title = t!("Colunas da lista de arquivos", "File list columns");
    settings_group(ui, title, |ui| {
        let columns = [
            (
                t!("Modificado em", "Date modified"),
                t!(
                    "Data e hora da última alteração.",
                    "Date and time of the last change."
                ),
                &mut s.show_column_modified,
            ),
            (
                t!("Tipo", "Type"),
                t!(
                    "Pasta ou extensão do arquivo. Some em janelas estreitas.",
                    "Folder or file extension. Hidden in narrow windows."
                ),
                &mut s.show_column_kind,
            ),
            (
                t!("Tamanho", "Size"),
                t!("Tamanho do arquivo.", "File size."),
                &mut s.show_column_size,
            ),
        ];
        for (label, description, value) in columns {
            changes.save |= toggle_card(ui, icon::LIST, label, description, value);
        }
    });
}

fn search(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    settings_group(ui, t!("Pesquisa", "Search"), |ui| {
        if toggle_card(
            ui,
            icon::MAGNIFYING_GLASS,
            t!("Buscar também nas subpastas", "Also search in subfolders"),
            t!(
                "A caixa de busca varre as subpastas em paralelo.",
                "The search box scans the subfolders in parallel."
            ),
            &mut s.search_subfolders,
        ) {
            changes.subfolders = true;
            changes.save = true;
        }
    });
}

fn sidebar_start(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let title = t!(
        "Painel esquerdo ao abrir o app",
        "Left pane when the app opens"
    );
    settings_group(ui, title, |ui| {
        for (key, label) in sidebar_groups() {
            let mut open = !s.start_closed.iter().any(|k| k == key);
            let description = t!(
                "Aberto ou fechado ao iniciar.",
                "Open or closed at startup."
            );
            if toggle_card(ui, icon::SQUARES_FOUR, label, description, &mut open) {
                set_member(&mut s.start_closed, key, !open);
                changes.sidebar_groups = true;
                changes.save = true;
            }
        }
    });
}

fn terminal_menu(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let title = t!("Menu das pastas: terminal", "Folder menu: terminal");
    settings_group(ui, title, |ui| {
        ui.label(caption(t!(
            "Itens mostrados ao clicar com o botão direito em uma pasta. Os comandos cargo só \
             aparecem em pastas com Cargo.toml e rodam no terminal, com a saída ao vivo.",
            "Items shown when you right-click a folder. The cargo commands only appear in folders \
             with Cargo.toml and run in the terminal, with live output."
        )));
        ui.add_space(SP_XS);
        for (key, label, command) in TERMINAL_MENU {
            let description = match command {
                None => t!(
                    "Abre o terminal na pasta.",
                    "Opens the terminal in the folder."
                )
                .to_string(),
                Some(cmd) => tf!(
                    "Executa \"{cmd}\" e deixa o terminal aberto.",
                    "Runs \"{cmd}\" and keeps the terminal open."
                ),
            };
            let label = terminal_menu_label(key, label);
            let mut on = s.terminal_menu.iter().any(|k| k == key);
            if toggle_card(ui, I::TERMINAL_WINDOW, label, &description, &mut on) {
                set_member(&mut s.terminal_menu, key, on);
                changes.save = true;
            }
        }
    });
}

fn config_file(ui: &mut egui::Ui, s: &mut ExplorerSettings, current: &Path, changes: &mut Changes) {
    let title = t!("Arquivo de configuração", "Configuration file");
    settings_group(ui, title, |ui| {
        settings_card(
            ui,
            Some(icon::FILE_TEXT),
            t!("Local", "Location"),
            &tf!("Em uso: {}", "In use: {}", current.display()),
            |ui| {
                let places = [
                    (ConfigLocation::AppFolder, ConfigLocation::AppFolder.label()),
                    (
                        ConfigLocation::WorkingDir,
                        t!("Pasta corrente", "Working folder"),
                    ),
                    (
                        ConfigLocation::Manual,
                        t!("Pasta informada", "Custom folder"),
                    ),
                ];
                changes.save |= choice(ui, "cfg-loc", &mut s.config_location, &places, 220.0);
            },
        );
        if s.config_location == ConfigLocation::Manual {
            custom_config_folder(ui, s, changes);
        }
    });
}

fn custom_config_folder(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let name = crate::app::settings_store::config_file_name();
    settings_card(
        ui,
        Some(icon::FOLDER),
        t!("Pasta informada", "Custom folder"),
        &tf!(
            "O arquivo será {name} dentro dela.",
            "The file will be {name} inside it."
        ),
        |ui| {
            let mut dir = s.config_dir.clone().unwrap_or_default();
            let hint = t!("ex.: ~/Configs/GTFiles", "e.g. ~/Configs/GTFiles");
            if text_box(ui, &mut dir, hint, FIELD_W).lost_focus() {
                s.config_dir = (!dir.trim().is_empty()).then(|| dir.trim().to_string());
                changes.save = true;
            } else {
                s.config_dir = (!dir.is_empty()).then_some(dir);
            }
        },
    );
}
