//! Página Configurações: cada grupo é um card e tudo vale na hora.
mod controls;
mod performance;
#[cfg(test)]
mod tests;
mod window;

use kit_rune::prelude::*;
use kit_rune::rune_kit::Callout;
use kit_rune::shell::Page;

use self::controls::{check, flip_member, note, toggle};
use crate::app::settings_store::config_file_name;
use crate::core::settings::{
    ConfigLocation, FILE_ROW_HEIGHT_OPTIONS, TERMINAL_MENU, sidebar_groups, terminal_menu_label,
};
use crate::gui::app::{GtApp, ToolbarAction};
use crate::gui::background::Request;
use crate::gui::desktop::{self, KwinRule};
use crate::gui::pages::Page as Shown;

/// Largura das listas de opções com texto.
const CHOICE_W: f32 = 200.0;

/// O que a página guarda entre um quadro e outro.
#[derive(Default)]
pub struct SettingsState {
    ordering_toolbar: bool,
    /// A lista de opções aberta.
    open_list: Option<&'static str>,
    /// Situação da regra do KDE, lida na primeira visita à página.
    kwin_rule: Option<KwinRule>,
    kwin_job: Request<bool>,
    /// Resultado da última tentativa de criar a regra.
    kwin_result: Option<Result<bool, String>>,
    /// Pasta informada para o arquivo de configuração, em edição.
    config_dir: TextEdit,
    config_name: String,
}

impl GtApp {
    pub(in crate::gui) fn poll_settings(&mut self, _tx: &mut Tx) -> bool {
        let created = self.poll_kwin_rule();
        if self.page != Shown::Settings || self.settings_view.kwin_rule.is_some() {
            return created;
        }
        // Primeira visita: o que depende do disco é lido aqui, não ao desenhar.
        let saved = self.ctrl.state.settings.config_dir.clone();
        let view = &mut self.settings_view;
        view.kwin_rule = Some(desktop::kwin_rule_state());
        view.config_name = config_file_name();
        view.config_dir.replace_text(saved.unwrap_or_default());
        true
    }

    pub(in crate::gui) fn settings_page(&self, k: &Kit, layer: &mut Vec<El>) -> Page {
        let column = |cards: Vec<El>| col().grow(1.0).min_w(340.0).gap(16.0).children(cards);
        let mut left = vec![
            self.appearance(k, layer),
            self.toolbar_card(k),
            self.details_card(k),
        ];
        if crate::app::update_check::SUPPORTED {
            left.push(self.updates(k));
        }
        left.push(self.list_columns(k));
        left.push(self.window_card(k));
        left.push(self.search_card(k));
        left.push(self.history_card(k));
        let right = vec![
            self.performance(k, layer),
            self.sidebar_start(k),
            self.terminal_menu(k),
            self.config_file(k, layer),
        ];
        Page::new(t!("Configurações", "Settings")).child(
            row()
                .w_full()
                .gap(16.0)
                .flex_wrap()
                .items_start()
                .child(column(left))
                .child(column(right)),
        )
    }

    fn toolbar_card(&self, k: &Kit) -> El {
        let settings = &self.ctrl.state.settings;
        let groups = ToolbarAction::GROUPS
            .into_iter()
            .zip([
                t!("Criar", "Create"),
                t!("Editar", "Edit"),
                t!("Arquivos", "Files"),
                t!("Exibição", "View"),
            ])
            .map(|(group, title)| {
                col()
                    .w_full()
                    .gap(6.0)
                    .child(text(title).font(k.ty.small_medium).color(k.c.text_muted))
                    .child(grid(162.0).gap(6.0).children(group.iter().map(|&action| {
                        let (key, _, label) = action.info();
                        check(
                            k,
                            format!("toolbar-{key}"),
                            label,
                            "",
                            action.shown(settings),
                            move |s| s.set_pref(|p| action.toggle(p)),
                        )
                    })))
            });
        let ordering = self.settings_view.ordering_toolbar;
        let visible = ToolbarAction::visible(settings);
        let switch = Button::new(if ordering {
            t!("Escolher botões", "Choose buttons")
        } else {
            t!("Ordenar botões", "Reorder buttons")
        })
        .disabled(!ordering && visible.len() < 2)
        .on_press(|s: &mut GtApp, tx: &mut Tx| {
            s.settings_view.ordering_toolbar = !s.settings_view.ordering_toolbar;
            tx.scroll_center_unless_visible_in_instant("body", "toolbar-order");
        })
        .build(k)
        .key("toolbar-order");
        let mut card = card(k, t!("Barra de comandos", "Command bar"), "")
            .key("toolbar-settings")
            .gap(12.0);
        if ordering {
            let reset = Button::new(t!("Restaurar ordem", "Reset order"))
                .disabled(settings.toolbar_order.is_empty())
                .on_press(|s: &mut GtApp| s.set_pref(|p| p.toolbar_order.clear()))
                .build(k)
                .key("toolbar-reset-order");
            let count = visible.len();
            return card
                .child(row().w_full().flex_wrap().gap(8.0).child(switch).child(reset))
                .child(note(k, t!("A lista segue a barra da esquerda para a direita. Use as setas para mudar a posição.",
                    "The list follows the toolbar from left to right. Use the arrows to move a button.")))
                .child(col().w_full().gap(4.0).children(visible.into_iter().enumerate().map(|(i,a)| {
                    toolbar_order_row(k,a,i,count)
                })));
        }
        let defaults = Button::new(t!("Restaurar padrão", "Restore defaults"))
            .disabled(settings.toolbar_commands.is_none() && settings.toolbar_order.is_empty())
            .on_press(|s: &mut GtApp| {
                s.set_pref(|p| {
                    p.toolbar_commands = None;
                    p.toolbar_order.clear();
                })
            })
            .build(k)
            .key("toolbar-defaults");
        card = card.child(
            row()
                .w_full()
                .flex_wrap()
                .gap(8.0)
                .child(switch)
                .child(defaults),
        );
        card.child(note(k, if visible.len() < 2 {
            t!("Marque pelo menos dois botões para mudar a ordem.", "Select at least two buttons to change their order.")
        } else {
            t!("Marque os botões que deseja no Explorador. Em janelas estreitas, os rótulos dão lugar aos ícones.",
                "Choose the buttons to show in Explorer. Narrow windows show icons without labels.")
        })).children(groups)
    }

    fn history_card(&self, k: &Kit) -> El {
        let location = self
            .ctrl
            .history
            .as_ref()
            .map(|h| h.path.display().to_string());
        card(k, t!("Histórico de operações", "Operation history"), "")
            .gap(12.0)
            .child(toggle(k, "save-operation-history", t!("Gravar novas operações", "Record new operations"),
                t!("Guarda caminhos, resultados e métricas neste computador até você limpar o histórico. Desativar mantém os registros anteriores.",
                   "Keep paths, outcomes and metrics on this computer until you clear history. Turning this off keeps earlier records."),
                self.ctrl.state.settings.record_history,
                |s| s.set_pref(|p| p.record_history = !p.record_history)))
            .children(location.map(|path| text(path).font(k.ty.small).color(k.c.text_muted).wrap_anywhere()))
            .child(row().child(Button::new(t!("Consultar histórico", "View history"))
                .on_press(|s: &mut GtApp| s.open_history()).build(k).key("settings-history")))
    }

    fn appearance(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let heights = FILE_ROW_HEIGHT_OPTIONS.iter();
        let heights: Vec<_> = heights.map(|&h| (h, format!("{h} px"))).collect();
        let name = t!("Altura das linhas", "Row height");
        let height = self.choice(
            k,
            layer,
            "row-height",
            name,
            96.0,
            &heights,
            self.ctrl.state.settings.file_row_height,
            |p| &mut p.file_row_height,
        );
        card(k, t!("Aparência", "Appearance"), "")
            .gap(16.0)
            .child(setting(
                k,
                t!("Tema do aplicativo", "App theme"),
                t!(
                    "Claro, escuro ou o mesmo do sistema.",
                    "Light, dark or the same as the system."
                ),
                theme_picker(self, k),
            ))
            .child(setting(
                k,
                t!("Cor de destaque", "Accent color"),
                t!(
                    "Botões, seleção e página atual.",
                    "Buttons, selection and current page."
                ),
                accent_picker(self, k),
            ))
            .child(setting(
                k,
                t!("Idioma", "Language"),
                t!(
                    "Português, inglês ou o mesmo do sistema.",
                    "Portuguese, English or the same as the system."
                ),
                language_picker(self, k),
            ))
            .child(setting(
                k,
                name,
                t!("Lista de arquivos.", "File list."),
                height,
            ))
    }

    fn details_card(&self, k: &Kit) -> El {
        card(k, t!("Painel de detalhes", "Details pane"), "").child(toggle(
            k,
            "details-pane",
            t!(
                "Mostrar detalhes do arquivo ou pasta",
                "Show details of the file or folder"
            ),
            t!(
                "Painel à direita da lista com as informações do item selecionado. Aparece em janelas largas.",
                "Pane to the right of the list with information about the selected item. Shown in wide windows."
            ),
            self.ctrl.state.settings.show_details_panel,
            |s| {
                s.set_pref(|p| p.show_details_panel = !p.show_details_panel);
            },
        ))
    }

    /// A consulta e o link para baixar ficam na barra de status (`app/status_bar.rs`).
    fn updates(&self, k: &Kit) -> El {
        card(k, t!("Atualizações", "Updates"), "").child(toggle(
            k,
            "check-updates",
            t!(
                "Procurar versão nova ao abrir",
                "Check for a new version on startup"
            ),
            t!(
                "Consulta as releases no GitHub e mostra na barra de status um link para baixar.",
                "Checks the GitHub releases and shows a download link in the status bar."
            ),
            self.ctrl.state.settings.check_updates,
            |s| s.set_pref(|p| p.check_updates = !p.check_updates),
        ))
    }

    fn list_columns(&self, k: &Kit) -> El {
        let p = &self.ctrl.state.settings;
        card(
            k,
            t!("Colunas da lista de arquivos", "File list columns"),
            "",
        )
        .gap(16.0)
        .child(note(
            k,
            t!(
                "Na lista, arraste um título para mudar a coluna de lugar e a divisória para mudar a largura.",
                "In the list, drag a heading to move its column and the divider to change its width."
            ),
        ))
        .child(toggle(
            k,
            "column-modified",
            t!("Modificado em", "Date modified"),
            t!(
                "Data e hora da última alteração.",
                "Date and time of the last change."
            ),
            p.show_column_modified,
            |s| s.set_pref(|p| p.show_column_modified = !p.show_column_modified),
        ))
        .child(toggle(
            k,
            "column-kind",
            t!("Tipo", "Type"),
            t!(
                "Pasta ou extensão do arquivo. Some em janelas estreitas.",
                "Folder or file extension. Hidden in narrow windows."
            ),
            p.show_column_kind,
            |s| s.set_pref(|p| p.show_column_kind = !p.show_column_kind),
        ))
        .child(toggle(
            k,
            "column-size",
            t!("Tamanho", "Size"),
            t!("Tamanho do arquivo.", "File size."),
            p.show_column_size,
            |s| s.set_pref(|p| p.show_column_size = !p.show_column_size),
        ))
    }

    fn search_card(&self, k: &Kit) -> El {
        let on = self.ctrl.state.settings.search_subfolders;
        card(k, t!("Pesquisa", "Search"), "").child(toggle(
            k,
            "search-subfolders",
            t!("Buscar também nas subpastas", "Also search in subfolders"),
            t!(
                "A caixa de busca varre as subpastas em paralelo.",
                "The search box scans the subfolders in parallel."
            ),
            on,
            // Só vale para a sessão: não há o que gravar. A pesquisa avançada tem a caixa dela, e por
            // isso não serve o `set_search_subfolders`, que também muda e refaz a que está ativa.
            move |s| {
                s.ctrl.state.settings.search_subfolders = !on;
                let tab = s.ctrl.state.active_tab();
                if tab.active_search_request.is_none() && !tab.search_text.trim().is_empty() {
                    s.ctrl.reload();
                }
            },
        ))
    }

    fn sidebar_start(&self, k: &Kit) -> El {
        let closed = &self.ctrl.state.settings.start_closed;
        let groups = sidebar_groups().map(|(key, label)| {
            let open = !closed.iter().any(|c| c == key);
            check(k, format!("start-{key}"), label, "", open, move |s| {
                s.set_pref(|p| flip_member(&mut p.start_closed, key));
                s.apply_sidebar_start_state();
            })
        });
        card(
            k,
            t!(
                "Painel esquerdo ao abrir o app",
                "Left pane when the app opens"
            ),
            "",
        )
        .child(note(
            k,
            t!(
                "Os grupos marcados começam abertos; os outros, fechados.",
                "Checked groups start open; the others start closed."
            ),
        ))
        .child(grid(200.0).gap(8.0).children(groups))
    }

    fn terminal_menu(&self, k: &Kit) -> El {
        let shown = &self.ctrl.state.settings.terminal_menu;
        let items = TERMINAL_MENU.iter().map(|&(key, label, command)| {
            let help = match command {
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
            let on = shown.iter().any(|s| s == key);
            check(k, format!("terminal-{key}"), label, &help, on, move |s| {
                s.set_pref(|p| flip_member(&mut p.terminal_menu, key));
            })
        });
        card(
            k,
            t!("Menu das pastas: terminal", "Folder menu: terminal"),
            "",
        )
        .child(note(
            k,
            t!(
                "Itens mostrados ao clicar com o botão direito em uma pasta. Os comandos cargo só \
                 aparecem em pastas com Cargo.toml e rodam no terminal, com a saída ao vivo.",
                "Items shown when you right-click a folder. The cargo commands only appear in folders \
                 with Cargo.toml and run in the terminal, with live output."
            ),
        ))
        .child(grid(200.0).gap(8.0).children(items))
    }

    fn config_file(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let place = self.ctrl.state.settings.config_location;
        let places = [
            (
                ConfigLocation::AppFolder,
                ConfigLocation::AppFolder.label().to_string(),
            ),
            (
                ConfigLocation::WorkingDir,
                t!("Pasta corrente", "Working folder").to_string(),
            ),
            (
                ConfigLocation::Manual,
                t!("Pasta informada", "Custom folder").to_string(),
            ),
        ];
        let name = t!("Local", "Location");
        let choice = self.choice(
            k,
            layer,
            "config-place",
            name,
            CHOICE_W,
            &places,
            place,
            |p| &mut p.config_location,
        );
        let hint = t!(
            "Pasta em que as preferências ficam gravadas.",
            "Folder where the preferences are stored."
        );
        let path = self.ctrl.state.config_path.display();
        let failed = self.save_error().map(|error| {
            Callout::danger()
                .title(error)
                .description(t!(
                    "Escolha outro local, em que você possa gravar.",
                    "Choose another location, one you can write to."
                ))
                .wrap_anywhere()
                .role("alert")
                .build(k)
                .key("config-error")
        });
        card(k, t!("Arquivo de configuração", "Configuration file"), "")
            .child(setting(k, name, hint, choice).key("config-row"))
            .children((place == ConfigLocation::Manual).then(|| self.config_dir_field(k)))
            .children(failed)
            .child(
                note(k, &tf!("Em uso: {path}", "In use: {path}"))
                    .wrap_anywhere()
                    .key("config-path"),
            )
    }

    fn config_dir_field(&self, k: &Kit) -> El {
        let view = &self.settings_view;
        let label = t!("Pasta informada", "Custom folder");
        let input = TextInput::new(&view.config_dir)
            .label(label)
            .placeholder(t!("ex.: ~/Configs/GTFiles", "e.g. ~/Configs/GTFiles"))
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.settings_view.config_dir)
            // O que está digitado vale mesmo se a janela for fechada antes de sair do campo.
            .on_change(|s: &mut GtApp, _: &mut Tx| {
                let typed = s.typed_config_dir();
                s.ctrl.state.settings.config_dir = typed;
            })
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.save_config_dir())
            .build(k)
            .key("config-dir");
        let name = &view.config_name;
        col()
            .key("config-dir-field")
            .gap(4.0)
            .on_focus_within_change(|s: &mut GtApp, inside, _: &mut Tx| {
                if !inside {
                    s.save_config_dir();
                }
            })
            .child(Field::new().label(label).control(input).build(k))
            .child(note(
                k,
                &tf!(
                    "O arquivo será {name} dentro dela.",
                    "The file will be {name} inside it."
                ),
            ))
    }

    fn typed_config_dir(&self) -> Option<String> {
        let typed = self.settings_view.config_dir.text.trim();
        (!typed.is_empty()).then(|| typed.to_string())
    }

    fn save_config_dir(&mut self) {
        let typed = self.typed_config_dir();
        self.set_pref(|p| p.config_dir = typed);
    }
}

fn toolbar_order_row(k: &Kit, action: ToolbarAction, i: usize, count: usize) -> El {
    use crate::gui::controls::tool;
    let (key, glyph, label) = action.info();
    let mover = |id: &str, symbol, hint: String, target: usize| {
        tool(symbol, &hint)
            .side(32.0)
            .disabled(target == i)
            .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                s.set_pref(|p| action.move_to(p, target));
                tx.scroll_center_unless_visible_in_instant("body", format!("position-{key}"));
            })
            .build(k)
            .key(format!("{id}-{key}"))
    };
    row()
        .key(format!("position-{key}"))
        .w_full()
        .items_center()
        .gap(4.0)
        .child(
            text((i + 1).to_string())
                .w(22.0)
                .font(k.ty.small_medium)
                .color(k.c.text_muted),
        )
        .child(icon(glyph, 18.0).color(k.c.text_accent).shrink())
        .child(
            text(label)
                .grow(1.0)
                .font(k.ty.small_medium)
                .color(k.c.text_base),
        )
        .child(mover(
            "first",
            &crate::gui::icons::TO_TOP,
            tf!("Mover {label} para o início", "Move {label} to the start"),
            0,
        ))
        .child(mover(
            "earlier",
            &icon::ARROW_UP,
            tf!(
                "Mover {label} uma posição para cima",
                "Move {label} up one position"
            ),
            i.saturating_sub(1),
        ))
        .child(mover(
            "later",
            &icon::ARROW_DOWN,
            tf!(
                "Mover {label} uma posição para baixo",
                "Move {label} down one position"
            ),
            (i + 1).min(count - 1),
        ))
        .child(mover(
            "last",
            &crate::gui::icons::TO_BOTTOM,
            tf!("Mover {label} para o fim", "Move {label} to the end"),
            count - 1,
        ))
}
