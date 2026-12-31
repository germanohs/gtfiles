//! Linha de endereço: navegação, terminal, caminho e busca rápida.
use std::time::Instant;

use crate::gui::pages::Page;
use kit_rune::prelude::*;
use kit_rune::rune_kit::Spinner;

use crate::core::models::{Crumb, build_breadcrumbs};
use crate::gui::app::GtApp;
use crate::gui::controls::{quiet, tool};
use crate::gui::icons;
use crate::gui::menus::MenuKind;
use crate::gui::network_dialog::NetworkForm;

/// Largura da linha a partir da qual o botão do terminal mostra o rótulo.
const TERMINAL_LABEL_MIN_W: f32 = 860.0;
/// Abaixo desta largura a busca fica embaixo do endereço.
const SEARCH_MIN_W: f32 = 640.0;

impl GtApp {
    pub(in crate::gui::app) fn address_row(&self, k: &Kit, width: f32) -> El {
        let line = row()
            .key("address-row")
            .w_full()
            .h(48.0)
            .px(8.0)
            .gap(2.0)
            .items_center()
            .children(self.navigation_buttons(k).map(El::keyboard_focus_only))
            .child(self.terminal_button(k, width))
            .child(self.address_bar(k, width).ml(8.0));
        if width >= SEARCH_MIN_W {
            let w = (width * 0.25).clamp(180.0, 320.0) + 76.0;
            line.child(self.search_box(k).w(w).ml(8.0))
        } else {
            col()
                .w_full()
                .child(line)
                .child(self.search_box(k).w_full().px(8.0).pb(6.0))
        }
    }

    fn navigation_buttons(&self, k: &Kit) -> [El; 4] {
        let tab = self.ctrl.state.active_tab();
        [
            tool(&icon::ARROW_LEFT, t!("Voltar (Alt+←)", "Back (Alt+←)"))
                .disabled(tab.back_stack.is_empty())
                .on_press(|s: &mut GtApp| s.nav_back())
                .build(k)
                .key("back"),
            tool(&icon::ARROW_RIGHT, t!("Avançar (Alt+→)", "Forward (Alt+→)"))
                .disabled(tab.forward_stack.is_empty())
                .on_press(|s: &mut GtApp| s.nav_forward())
                .build(k)
                .key("forward"),
            tool(
                &icon::ARROW_UP,
                t!("Pasta acima (Alt+↑)", "Up one folder (Alt+↑)"),
            )
            .disabled(tab.current_path.parent().is_none())
            .on_press(|s: &mut GtApp| s.nav_up())
            .build(k)
            .key("up"),
            tool(
                &icons::ARROW_CLOCKWISE,
                t!("Atualizar (F5)", "Refresh (F5)"),
            )
            .on_press(|s: &mut GtApp| s.reload_keep_selection())
            .build(k)
            .key("refresh"),
        ]
    }

    fn terminal_button(&self, k: &Kit, width: f32) -> El {
        let tip = t!(
            "Abrir esta pasta no terminal (Shift+F4)",
            "Open this folder in the terminal (Shift+F4)"
        );
        let open = |s: &mut GtApp| s.open_terminal_here();
        let button = if width >= TERMINAL_LABEL_MIN_W {
            quiet(&icon::TERMINAL_WINDOW, "Terminal")
                .help(tip)
                .on_press(open)
                .build(k)
        } else {
            tool(&icon::TERMINAL_WINDOW, tip).on_press(open).build(k)
        };
        button.key("terminal").keyboard_focus_only()
    }

    /// Troca as pastas do caminho pelo campo de texto, com tudo selecionado.
    pub(in crate::gui) fn edit_address(&mut self) {
        let path = self.ctrl.state.active_tab().current_path.clone();
        self.show_address_editor(&path.to_string_lossy());
    }

    pub(in crate::gui::app) fn show_address_editor(&mut self, shown: &str) {
        let mut edit = TextEdit::new(shown);
        edit.set_selection(0, shown.len());
        self.address = Some(edit);
        self.focus = Some("address");
    }

    fn submit_address(&mut self) {
        let Some(edit) = self.address.take() else {
            return;
        };
        let typed = edit.text.to_string();
        self.focus = Some("list");
        if let Some(request) = self.ctrl.navigate_address(&typed) {
            self.network = Some(NetworkForm::from_request(&request));
        } else if !typed.trim().is_empty() {
            self.submitted_address = Some((self.ctrl.state.load_version, typed));
            self.after_navigation();
        }
    }

    fn address_bar(&self, k: &Kit, width: f32) -> El {
        match &self.address {
            Some(edit) => TextInput::new(edit)
                .label(t!("Endereço", "Address"))
                .placeholder(t!(
                    "Caminho, ~/pasta, smb://servidor/pasta, sftp://…",
                    "Path, ~/folder, smb://server/folder, sftp://…"
                ))
                .width(None)
                .on_edit_opt(|s: &mut GtApp| s.address.as_mut())
                .on_submit(|s: &mut GtApp, _: &mut Tx| s.submit_address())
                .build(k)
                .key("address")
                .on_escape(|s: &mut GtApp, _| s.leave_field())
                .on_focus_within_change(|s: &mut GtApp, within, _| {
                    if !within {
                        s.address = None;
                    }
                })
                .grow(1.0)
                .min_w(0.0),
            None => self.breadcrumbs(k, width),
        }
    }

    /// Pastas clicáveis do caminho atual. O espaço vazio depois delas abre a edição.
    fn breadcrumbs(&self, k: &Kit, width: f32) -> El {
        let current = &self.ctrl.state.active_tab().current_path;
        let crumbs = build_breadcrumbs(current);
        // Só os últimos trechos que cabem.
        let fits = ((width * 0.45 / 110.0) as usize).max(2);
        let skip = crumbs.len().saturating_sub(fits);
        let last = crumbs.len().saturating_sub(1);
        let glyph = if *current == crate::platform::paths::home_dir() {
            &icon::HOUSE
        } else {
            &icon::FOLDER_OPEN
        };
        let mut bar = row()
            .key("breadcrumbs")
            .role("navigation")
            .label(t!("Caminho", "Path"))
            .help(shortcut!(
                "Clique para digitar um endereço",
                "Click to type an address",
                "L"
            ))
            .grow(1.0)
            .min_w(0.0)
            .h(32.0)
            .px(8.0)
            .gap(2.0)
            .items_center()
            .radius(8.0)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_base)
            .clip_rounded(8.0)
            .on_background_press(|s: &mut GtApp| s.edit_address())
            .on_secondary_press(|s: &mut GtApp, at, _| s.open_menu(MenuKind::Address, at))
            .child(icon(glyph, 15.0).color(k.c.text_accent));
        if skip > 0 {
            bar = bar.child(text("…").color(k.c.text_faint).pl(4.0));
        }
        for (i, crumb) in crumbs.iter().enumerate().skip(skip) {
            if i > 0 {
                bar = bar.child(icon(&icon::CARET_RIGHT, 11.0).color(k.c.text_faint));
            }
            bar = bar.child(self.crumb(k, i, crumb, i == last));
        }
        bar
    }

    fn crumb(&self, k: &Kit, i: usize, crumb: &Crumb, last: bool) -> El {
        let ink = if last { k.c.text_base } else { k.c.text_muted };
        let (open, menu) = (crumb.path.clone(), crumb.path.clone());
        let button = row()
            .key(format!("crumb{i}"))
            .role("button")
            .label(crumb.name.clone())
            .focusable(true)
            .keyboard_focus_only()
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .h(24.0)
            .px(6.0)
            .min_w(24.0)
            .shrink()
            .radius(6.0)
            .items_center()
            .justify_center()
            .hover(k.c.hover)
            .on_press(move |s: &mut GtApp| {
                if last {
                    s.edit_address();
                } else {
                    s.navigate(open.clone());
                }
            })
            .on_secondary_press(move |s: &mut GtApp, at, _| {
                s.open_menu(MenuKind::Crumb(menu.clone()), at);
            })
            .child(
                text(crumb.name.clone())
                    .font(k.ty.small)
                    .color(ink)
                    .truncate(),
            );
        self.drop_zone(button, k, &crumb.path)
    }

    fn search_box(&self, k: &Kit) -> El {
        let st = &self.ctrl.state;
        let advanced = st.active_tab().active_search_request.is_some();
        let subfolders = self.ctrl.searches_subfolders();
        let hint = if advanced {
            t!("Filtrar resultados", "Filter results")
        } else if subfolders {
            t!("Buscar em subpastas", "Search subfolders")
        } else {
            t!("Buscar nesta pasta", "Search this folder")
        };
        let leading = if st.is_loading || st.is_searching {
            Spinner::new()
                .size(16.0)
                .color(k.c.text_accent)
                .build(k)
                .key("search-spinner")
        } else {
            icon(&icon::MAGNIFYING_GLASS, 15.0).color(k.c.text_muted)
        };
        let input = TextInput::new(&self.search)
            .label(shortcut!("Pesquisar", "Search", "F"))
            .placeholder(hint)
            .leading(leading)
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.search)
            .on_change(|s: &mut GtApp, _: &mut Tx| s.search_debounce = Some(Instant::now()))
            .on_submit(|s: &mut GtApp, _: &mut Tx| {
                s.search_debounce = None;
                s.apply_search_input();
                s.focus = Some("list");
            })
            .build(k)
            .key("search")
            .on_escape(|s: &mut GtApp, _| {
                s.cancel_search_input();
                s.focus = Some("list");
            })
            .grow(1.0)
            .min_w(0.0);
        let clear = (advanced || !self.search.text.is_empty()).then(|| {
            let label = if advanced {
                t!("Sair da pesquisa", "Exit search")
            } else {
                t!("Limpar pesquisa", "Clear search")
            };
            tool(&icon::X, label)
                .side(30.0)
                .on_press(|s: &mut GtApp| s.exit_search())
                .build(k)
                .key(if advanced {
                    "exit-search"
                } else {
                    "clear-search"
                })
                .keyboard_focus_only()
        });
        let stop = st.is_searching.then(|| {
            tool(&icon::STOP, t!("Parar pesquisa", "Stop search"))
                .side(30.0)
                .on_press(|s: &mut GtApp| s.cancel_search_input())
                .build(k)
                .key("stop-search")
                .keyboard_focus_only()
        });
        let scope = tool(
            &icons::TREE_STRUCTURE,
            t!(
                "Pesquisar também nas subpastas",
                "Also search in subfolders"
            ),
        )
        .pressed(subfolders)
        .side(32.0)
        .on_press(move |s: &mut GtApp| s.ctrl.set_search_subfolders(!subfolders))
        .build(k)
        .key("search-subfolders")
        .keyboard_focus_only();
        let more = if advanced {
            tool(&icons::ROWS, t!("Resultados da pesquisa", "Search results"))
        } else {
            tool(
                &icon::FUNNEL,
                shortcut!("Pesquisa avançada", "Advanced search", "Shift+F"),
            )
        }
        .side(32.0)
        .on_press(|s: &mut GtApp| s.select_page(Page::Search))
        .build(k)
        .key(if advanced {
            "search-results"
        } else {
            "advanced-search"
        })
        .keyboard_focus_only();
        row()
            .gap(2.0)
            .items_center()
            .child(input)
            .children(stop)
            .children(clear)
            .child(scope)
            .child(more)
    }
}
