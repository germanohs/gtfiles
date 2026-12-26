//! Barra de comandos da lista. As abas e a linha de endereço ficam nos submódulos.
mod address;
mod tabs;

use kit_rune::prelude::*;
use kit_rune::rune::Icon;
use kit_rune::rune_kit::Spinner;

use super::GtApp;
use crate::gui::controls::{quiet, separator, tool};
use crate::gui::icons;
use crate::gui::modals::PromptKind;
use crate::gui::pages::Page;

/// Largura a partir da qual os comandos mostram o rótulo.
const LABELS_MIN_W: f32 = 1100.0;

/// Comando com rótulo quando cabe e só com o ícone quando não cabe.
struct Command {
    icon: &'static Icon,
    label: &'static str,
    key: &'static str,
    disabled: bool,
    pressed: Option<bool>,
}

impl Command {
    fn build(self, k: &Kit, labels: bool, act: impl Fn(&mut GtApp) + 'static) -> El {
        let button = if labels {
            let mut button = quiet(self.icon, self.label).disabled(self.disabled);
            if let Some(on) = self.pressed {
                button = button.pressed(on);
            }
            button.on_press(act).build(k)
        } else {
            let mut button = tool(self.icon, self.label).disabled(self.disabled);
            if let Some(on) = self.pressed {
                button = button.pressed(on);
            }
            button.on_press(act).build(k)
        };
        button.key(self.key).keyboard_focus_only()
    }
}

impl GtApp {
    /// Comandos dos itens à esquerda; exibição, pesquisa e painéis à direita. O clique num botão
    /// não leva o foco (`keyboard_focus_only`): o Enter seguinte é da lista, não dele.
    pub(super) fn list_toolbar(&self, k: &Kit, width: f32) -> El {
        let labels = width >= LABELS_MIN_W;
        let new_folder = Command {
            icon: &icons::FOLDER_PLUS,
            label: t!("Nova pasta", "New folder"),
            key: "new-folder",
            disabled: false,
            pressed: None,
        };
        row()
            .key("commands")
            .role("toolbar")
            .label(t!("Comandos", "Commands"))
            .w_full()
            .px(8.0)
            .pb(6.0)
            .gaps(2.0, 4.0)
            .flex_wrap()
            .items_center()
            .child(new_folder.build(k, labels, |s| s.open_prompt(PromptKind::NewFolder)))
            .child(separator(k))
            .children(self.selection_commands(k).map(El::keyboard_focus_only))
            .child(separator(k))
            .children(self.item_commands(k, labels))
            .child(el().grow(1.0))
            .children(
                self.search_status(k)
                    .into_iter()
                    .map(El::keyboard_focus_only),
            )
            .children(self.view_toggles(k).map(El::keyboard_focus_only))
            .child(separator(k))
            .child(self.details_toggle(k, labels))
            .child(self.operations_toggle(k))
    }

    /// Área de transferência, renomear e excluir: só com ícones.
    fn selection_commands(&self, k: &Kit) -> [El; 5] {
        let none = self.selected.is_empty();
        [
            tool(&icons::SCISSORS, shortcut!("Recortar", "Cut", "X"))
                .disabled(none)
                .on_press(|s: &mut GtApp| s.cut_selection_to_clipboard())
                .build(k)
                .key("cut"),
            tool(&icon::COPY, shortcut!("Copiar", "Copy", "C"))
                .disabled(none)
                .on_press(|s: &mut GtApp| s.copy_selection_to_clipboard())
                .build(k)
                .key("copy"),
            tool(&icon::CLIPBOARD, shortcut!("Colar", "Paste", "V"))
                .on_press(|s: &mut GtApp| s.paste_into(None, false))
                .build(k)
                .key("paste"),
            tool(&icon::PENCIL_SIMPLE, t!("Renomear (F2)", "Rename (F2)"))
                .disabled(self.selected.len() != 1)
                .on_press(|s: &mut GtApp| s.begin_rename_selected())
                .build(k)
                .key("rename-command"),
            tool(&icon::TRASH, t!("Excluir (Delete)", "Delete (Delete)"))
                .disabled(none)
                .on_press(|s: &mut GtApp| s.request_delete(false))
                .build(k)
                .key("delete"),
        ]
    }

    fn item_commands(&self, k: &Kit, labels: bool) -> [El; 2] {
        let compress = Command {
            icon: &icons::ARCHIVE,
            label: t!("Compactar", "Compress"),
            key: "compress",
            disabled: self.selected.is_empty(),
            pressed: None,
        };
        let properties = Command {
            icon: &icon::INFO,
            label: t!("Propriedades", "Properties"),
            key: "properties",
            disabled: false,
            pressed: None,
        };
        [
            compress.build(k, labels, |s| s.compress_dialog(s.selected_paths())),
            properties.build(k, labels, |s| s.open_properties(s.selected_paths())),
        ]
    }

    fn operations_toggle(&self, k: &Kit) -> El {
        let running = self.ctrl.state.active_operation_count();
        let button = tool(
            &icons::STACK,
            t!("Operações em andamento", "Operations in progress"),
        )
        .pressed(self.ops_open)
        .on_press(|s: &mut GtApp| {
            s.ops_open = !s.ops_open;
            s.ops_auto_close = None;
        })
        .build(k)
        .key("operations-toggle")
        .keyboard_focus_only();
        let count = (running > 0).then(|| {
            text(running.to_string())
                .font(k.ty.small_medium)
                .color(k.c.text_accent)
                .px(4.0)
        });
        row().items_center().child(button).children(count)
    }

    fn details_toggle(&self, k: &Kit, labels: bool) -> El {
        let details = Command {
            icon: &icons::SIDEBAR_SIMPLE,
            label: t!("Detalhes", "Details"),
            key: "details-toggle",
            disabled: false,
            pressed: Some(self.details_open),
        };
        details.build(k, labels, |s| s.details_open = !s.details_open)
    }

    /// Itens ocultos, busca nas subpastas e pesquisa avançada.
    fn view_toggles(&self, k: &Kit) -> [El; 3] {
        let hidden = self.ctrl.state.show_hidden;
        let subfolders = self.ctrl.state.settings.search_subfolders;
        [
            tool(
                if hidden { &icon::EYE } else { &icon::EYE_SLASH },
                shortcut!("Mostrar ocultos", "Show hidden files", "H"),
            )
            .pressed(hidden)
            .on_press(move |s: &mut GtApp| s.set_show_hidden(!hidden))
            .build(k)
            .key("show-hidden"),
            tool(
                &icons::TREE_STRUCTURE,
                t!(
                    "Pesquisar também nas subpastas",
                    "Also search in subfolders"
                ),
            )
            .pressed(subfolders)
            .on_press(move |s: &mut GtApp| {
                s.ctrl.set_search_subfolders(!subfolders);
                s.ctrl.state.save_settings();
            })
            .build(k)
            .key("search-subfolders"),
            tool(
                &icon::FUNNEL,
                shortcut!("Pesquisa avançada", "Advanced search", "Shift+F"),
            )
            .on_press(|s: &mut GtApp| s.page = Page::Search)
            .build(k)
            .key("advanced-search"),
        ]
    }

    /// Andamento da leitura ou da busca e a saída do modo de pesquisa.
    fn search_status(&self, k: &Kit) -> Vec<El> {
        let st = &self.ctrl.state;
        let mut shown = Vec::new();
        if st.is_loading || st.is_searching {
            shown.push(
                Spinner::new()
                    .size(16.0)
                    .color(k.c.text_accent)
                    .build(k)
                    .key("search-spinner"),
            );
        }
        if st.is_searching {
            shown.push(
                Button::new(t!("Parar", "Stop"))
                    .icon(&icon::STOP)
                    .on_press(|s: &mut GtApp| s.cancel_search_input())
                    .build(k)
                    .key("stop-search"),
            );
        }
        if st.active_tab().active_search_request.is_some() {
            shown.push(
                Button::new(t!("Sair da pesquisa", "Exit search"))
                    .icon(&icon::X)
                    .on_press(|s: &mut GtApp| s.exit_search())
                    .build(k)
                    .key("exit-search"),
            );
            shown.push(
                Button::new(t!("Resultados", "Results"))
                    .icon(&icons::ROWS)
                    .on_press(|s: &mut GtApp| s.page = Page::Search)
                    .build(k)
                    .key("search-results"),
            );
        }
        shown
    }
}
