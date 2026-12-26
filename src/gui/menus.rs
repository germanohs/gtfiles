//! Menu do botão direito. Só um fica aberto por vez; cada área diz o tipo do menu e os itens dele.
mod list;

use std::path::{Path, PathBuf};

use kit_rune::prelude::*;
use kit_rune::rune::{Icon, PointerPress};
use kit_rune::rune_kit::{MenuEntry, MenuItem, context_menu};

use super::app::GtApp;
use super::icons;
use super::sidebar::SidebarTarget;
use crate::core::settings::{TERMINAL_MENU, terminal_menu_label};

/// Sobre o que o menu age.
#[derive(Clone)]
pub enum MenuKind {
    /// Os itens selecionados na lista.
    Items,
    /// A pasta atual, pelo vazio da lista.
    Folder,
    /// A pasta atual, pelo vazio da barra de endereço.
    Address,
    /// Uma pasta do caminho na barra de endereço.
    Crumb(PathBuf),
    /// Uma linha do painel esquerdo.
    Sidebar(SidebarTarget),
    /// O título na posição `place` entre as colunas à vista.
    Column { shown: Vec<String>, place: usize },
}

pub struct ContextMenu {
    kind: MenuKind,
    at: PointerPress,
    /// Submenu aberto.
    sub: Option<&'static str>,
    /// A pasta do menu tem um `Cargo.toml`, então os comandos do cargo aparecem.
    cargo: bool,
}

/// Item que fecha o menu e chama `act`. Desativado, continua visível.
pub(super) fn entry(
    glyph: Option<&'static Icon>,
    label: impl Into<String>,
    keys: &str,
    enabled: bool,
    act: impl Fn(&mut GtApp, &mut Tx) + 'static,
) -> MenuEntry {
    let mut item =
        MenuItem::new(label)
            .aria_disabled(!enabled)
            .on_select_tx(move |s: &mut GtApp, tx| {
                s.menu = None;
                act(s, tx);
            });
    if let Some(glyph) = glyph {
        item = item.icon(glyph);
    }
    if !keys.is_empty() {
        item = item.shortcut(keys);
    }
    MenuEntry::Item(Box::new(item))
}

impl GtApp {
    pub(super) fn open_menu(&mut self, kind: MenuKind, at: PointerPress) {
        let current = &self.ctrl.state.active_tab().current_path;
        let folder = match &kind {
            MenuKind::Items => self
                .selection()
                .next()
                .filter(|item| item.is_directory)
                .map(|item| item.full_path.as_path()),
            MenuKind::Folder | MenuKind::Address => Some(current.as_path()),
            MenuKind::Crumb(path) => Some(path.as_path()),
            MenuKind::Sidebar(target) => target.folder(),
            MenuKind::Column { .. } => None,
        };
        self.menu = Some(ContextMenu {
            cargo: folder.is_some_and(|dir| dir.join("Cargo.toml").is_file()),
            kind,
            at,
            sub: None,
        });
    }

    fn menu_entries(&self, menu: &ContextMenu) -> Vec<MenuEntry> {
        match &menu.kind {
            MenuKind::Items => self.item_entries(),
            MenuKind::Folder => self.folder_entries(),
            MenuKind::Address => self.address_entries(),
            MenuKind::Crumb(path) => self.crumb_entries(path),
            MenuKind::Sidebar(target) => self.sidebar_entries(target),
            MenuKind::Column { shown, place } => self.column_entries(shown, *place),
        }
    }

    /// A página com o menu aberto por cima dela, se houver um.
    pub(super) fn with_menu(&self, page: El, k: &Kit, layer: &mut Vec<El>) -> El {
        let mut shown = context_menu("menu", page, self.menu.as_ref().map(|m| m.at))
            .min_width(240.0)
            // Nenhum elemento tem esta chave: assim o foco volta para quem o tinha. Sem ela, iria
            // para o primeiro controle da página, e o Enter acionaria a primeira aba.
            .focus_return("menu-opener")
            .on_close(|s: &mut GtApp| s.menu = None);
        for entry in self.menu.iter().flat_map(|menu| self.menu_entries(menu)) {
            shown = match entry {
                MenuEntry::Item(item) => shown.item(*item),
                _ => shown.separator(),
            };
        }
        shown.build(k, layer).grow(1.0).min_w(0.0).h_full()
    }

    /// Item que abre um submenu. `key` o identifica entre os submenus do mesmo menu.
    fn submenu(
        &self,
        key: &'static str,
        glyph: Option<&'static Icon>,
        label: &str,
        entries: Vec<MenuEntry>,
    ) -> MenuEntry {
        let open = self.menu.as_ref().is_some_and(|m| m.sub == Some(key));
        let mut item =
            MenuItem::new(label)
                .submenu(entries, open)
                .on_submenu(move |s: &mut GtApp, open| {
                    if let Some(menu) = &mut s.menu {
                        menu.sub = open.then_some(key);
                    }
                });
        if let Some(glyph) = glyph {
            item = item.icon(glyph);
        }
        MenuEntry::Item(Box::new(item))
    }

    /// Abrir no terminal e os comandos do cargo escolhidos em Configurações.
    pub(super) fn terminal_entries(&self, dir: &Path, keys: &str) -> Vec<MenuEntry> {
        let wanted = &self.ctrl.state.settings.terminal_menu;
        let cargo = self.menu.as_ref().is_some_and(|m| m.cargo);
        let mut entries = Vec::new();
        for &(key, label, command) in TERMINAL_MENU {
            if !wanted.iter().any(|k| k == key) || (command.is_some() && !cargo) {
                continue;
            }
            let label = terminal_menu_label(key, label);
            let dir = dir.to_path_buf();
            entries.push(match command {
                None => entry(
                    Some(&icon::TERMINAL_WINDOW),
                    label,
                    keys,
                    true,
                    move |s, _| s.open_terminal_at(&dir),
                ),
                Some(command) => entry(
                    Some(&icon::TERMINAL_WINDOW),
                    tf!("{label} (no terminal)", "{label} (in the terminal)"),
                    "",
                    true,
                    move |s, _| s.run_in_terminal_at(&dir, command),
                ),
            });
        }
        entries
    }

    fn copy_path_entry(&self, path: &Path) -> MenuEntry {
        let path = path.to_path_buf();
        entry(
            Some(&icons::CLIPBOARD_TEXT),
            t!("Copiar caminho", "Copy path"),
            "",
            true,
            move |s, tx| s.copy_path_text(tx, std::slice::from_ref(&path)),
        )
    }

    fn crumb_entries(&self, path: &Path) -> Vec<MenuEntry> {
        let tab = path.to_path_buf();
        let mut entries = vec![
            entry(
                Some(&icon::PLUS),
                t!("Abrir em nova aba", "Open in new tab"),
                "",
                true,
                move |s, _| s.open_tab(tab.clone()),
            ),
            self.copy_path_entry(path),
            MenuEntry::Separator,
        ];
        entries.extend(self.terminal_entries(path, ""));
        entries
    }

    fn address_entries(&self) -> Vec<MenuEntry> {
        let current = &self.ctrl.state.active_tab().current_path;
        let mut entries = self.terminal_entries(current, "Shift+F4");
        entries.extend([
            MenuEntry::Separator,
            self.copy_path_entry(current),
            entry(
                Some(&icon::PENCIL_SIMPLE),
                t!("Editar endereço", "Edit address"),
                shortcut!("L"),
                true,
                |s, _| s.edit_address(),
            ),
        ]);
        entries
    }
}
