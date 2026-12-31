//! Atalhos do explorador e navegação por teclado.
use std::time::Instant;

use kit_rune::prelude::Tx;
use kit_rune::rune::{Key, KeyEvent};

use super::GtApp;
use crate::gui::modals::PromptKind;
use crate::gui::pages::Page;

impl GtApp {
    /// Teclas que o controle em foco não usou. Devolve `true` se a tecla fez algo aqui.
    pub(in crate::gui) fn on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        // Com um diálogo aberto nenhum atalho age por trás dele (a pasta não muda sob o diálogo).
        if self.modal.is_some()
            || self.network.is_some()
            || self.menu.is_some()
            || self.properties.has_focus()
        {
            return false;
        }
        let command = command_of(ev);
        if self.history_key(ev, command) {
            return true;
        }
        // Com uma prévia na tela os itens ainda vão mudar. Com a lista vazia (uma pasta lenta, uma
        // pesquisa) dá para voltar, trocar de aba ou desistir.
        let state = &self.ctrl.state;
        if state.is_loading && !state.all_items.is_empty() {
            return false;
        }
        let mods = ev.mods;
        match (command, mods.shift) {
            ('f', true) => {
                self.select_page(Page::Search);
                return true;
            }
            (',', _) => {
                self.select_page(Page::Settings);
                return true;
            }
            _ => {}
        }
        // Os demais atalhos são do explorador: em outra página agiriam numa pasta que não está na tela.
        if self.page != Page::Explorer {
            return false;
        }
        if self.tab_key(ev, command) || self.folder_key(ev, command) {
            return true;
        }
        if tx.text_focused() || self.rename.is_some() {
            return false;
        }
        if self.clipboard_key(command, mods.shift, tx) {
            return true;
        }
        // Enter, setas e letras são do botão alcançado pelo teclado.
        if tx.focused().is_some_and(|key| key != "list") && tx.focus_visible() {
            return false;
        }
        self.item_key(ev)
            || self.arrow_key(ev)
            || (self.nav_focus.is_none() && self.type_ahead_key(ev))
    }

    /// Esc num campo do explorador: desiste do endereço ou do nome e volta para a lista.
    pub(in crate::gui) fn leave_field(&mut self) {
        self.address = None;
        self.rename = None;
        self.focus = Some("list");
    }

    /// Endereço, busca e abas.
    fn tab_key(&mut self, ev: &KeyEvent, command: char) -> bool {
        if ev.mods.cmd
            && ev.mods.shift
            && !ev.mods.alt
            && matches!(ev.key, Key::PageUp | Key::PageDown)
        {
            self.move_active_tab(if ev.key == Key::PageUp { -1 } else { 1 });
            return true;
        }
        match command {
            'l' => self.edit_address(),
            'f' => {
                self.search.set_selection(0, self.search.text.len());
                self.focus = Some("search");
            }
            't' => {
                let path = self.ctrl.state.active_tab().current_path.clone();
                self.open_tab(path);
            }
            'w' => {
                if self.ctrl.state.tabs().len() > 1 {
                    let active = self.ctrl.state.active_tab_index();
                    self.close_tab(active);
                }
            }
            _ if ev.key == Key::Tab && ev.mods.cmd => {
                self.cycle_tab(if ev.mods.shift { -1 } else { 1 });
            }
            _ => return false,
        }
        true
    }

    /// Pasta atual: recarregar, terminal, ocultos, nova pasta, navegação e propriedades.
    fn folder_key(&mut self, ev: &KeyEvent, command: char) -> bool {
        let (shift, alt) = (ev.mods.shift, ev.mods.alt);
        match (&ev.key, command) {
            (Key::Function(5), _) => self.reload_keep_selection(),
            (Key::Function(4), _) if shift => self.open_terminal_here(),
            (_, 'h') => {
                let shown = self.ctrl.visible_hidden();
                self.set_show_hidden(!shown);
            }
            (_, 'n') if shift => self.open_prompt(PromptKind::NewFolder),
            (Key::Left, _) if alt => self.nav_back(),
            (Key::Right, _) if alt => self.nav_forward(),
            (Key::BrowserBack, _) => self.nav_back(),
            (Key::BrowserForward, _) => self.nav_forward(),
            (Key::Up, _) if alt => self.nav_up(),
            (Key::Enter, _) if alt => self.open_properties(self.selected_paths()),
            _ => return false,
        }
        true
    }

    /// Recortar, copiar, colar, desfazer e selecionar tudo. Com foco no painel esquerdo, valem para
    /// a pasta focada.
    fn clipboard_key(&mut self, command: char, shift: bool, tx: &mut Tx) -> bool {
        let folder = self.nav_focus.clone();
        match (command, folder) {
            ('c', Some(folder)) if shift => self.copy_path_text(tx, &[folder]),
            ('c', None) if shift => self.copy_selected_paths(tx),
            ('c', Some(folder)) => self.put_paths_on_clipboard(vec![folder], false),
            ('c', None) => self.copy_selection_to_clipboard(),
            ('x', Some(folder)) => self.put_paths_on_clipboard(vec![folder], true),
            ('x', None) => self.cut_selection_to_clipboard(),
            // Com foco no painel esquerdo, cola DENTRO da pasta focada.
            ('v', folder) => self.paste_into(folder, false),
            ('z', _) if !shift => self.undo_last(),
            ('a', _) => {
                self.select_all();
                // O próximo comando de teclado (Menu ou Shift+F10) atua na lista
                // mesmo quando a janela acabou de abrir.
                tx.focus("list", true);
            }
            _ => return false,
        }
        true
    }

    /// Teclas que agem nos itens selecionados.
    fn item_key(&mut self, ev: &KeyEvent) -> bool {
        if ev.mods.cmd || ev.mods.alt {
            return false;
        }
        match ev.key {
            Key::Delete => self.request_delete(false),
            Key::Function(2) => self.begin_rename_selected(),
            Key::Backspace => self.nav_up(),
            Key::Enter => self.open_selected(),
            Key::Escape if self.ctrl.state.is_searching => self.cancel_search_input(),
            Key::Escape => self.clear_selection(),
            _ => return false,
        }
        true
    }

    /// Busca por digitação: letras sem Ctrl/Alt posicionam no item que começa com elas.
    fn type_ahead_key(&mut self, ev: &KeyEvent) -> bool {
        let Key::Text(typed) = &ev.key else {
            return false;
        };
        if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
            return false;
        }
        let st = &self.ctrl.state;
        let found = self.type_ahead.push(
            typed,
            Instant::now(),
            st.visible.len(),
            self.cursor_row,
            |row| st.all_items[st.visible[row]].name.as_str(),
        );
        if let Some(row) = found {
            self.select_row(row, false, false);
            self.scroll_to_row = Some(row);
        }
        found.is_some()
    }

    /// Setas, páginas e extremos da lista. Com Shift, estende a seleção.
    fn arrow_key(&mut self, ev: &KeyEvent) -> bool {
        let Some(last) = self.ctrl.state.visible.len().checked_sub(1) else {
            return false;
        };
        if ev.mods.cmd || ev.mods.alt {
            return false;
        }
        let cur = self.cursor_row.unwrap_or(0).min(last);
        // Uma linha de contexto entre páginas, também com o painel de operações aberto.
        let page = ((self.list.height / self.row_height()).floor() as usize)
            .saturating_sub(1)
            .max(1);
        let row = match ev.key {
            Key::Down if self.cursor_row.is_none() => 0,
            Key::Down => (cur + 1).min(last),
            Key::Up => cur.saturating_sub(1),
            Key::PageDown => cur.saturating_add(page).min(last),
            Key::PageUp => cur.saturating_sub(page),
            Key::Home => 0,
            Key::End => last,
            _ => return false,
        };
        self.select_row(row, ev.mods.shift, false);
        self.scroll_to_row = Some(row);
        true
    }
}

/// A letra do atalho com Ctrl, também pelas teclas antigas da área de transferência; `\0` se não
/// for um.
fn command_of(ev: &KeyEvent) -> char {
    let mods = ev.mods;
    match &ev.key {
        Key::Command(c) if !mods.alt => c.to_ascii_lowercase(),
        Key::Insert if mods.cmd => 'c',
        Key::Insert if mods.shift => 'v',
        _ => '\0',
    }
}

#[cfg(test)]
mod tests {
    use kit_rune::rune::Mods;

    use super::*;

    #[test]
    fn as_teclas_antigas_copiam_recortam_e_colam() {
        let (ctrl, shift) = (
            Mods {
                cmd: true,
                ctrl: true,
                ..Mods::NONE
            },
            Mods {
                shift: true,
                ..Mods::NONE
            },
        );
        let command = |key, mods| command_of(&KeyEvent { key, mods });
        assert_eq!(command(Key::Command('C'), ctrl), 'c');
        assert_eq!(command(Key::Insert, ctrl), 'c');
        assert_eq!(command(Key::Insert, shift), 'v');
        assert_eq!(command(Key::Insert, Mods::NONE), '\0');
        assert_eq!(command(Key::Delete, shift), '\0');
        assert_eq!(command(Key::Delete, Mods::NONE), '\0');
    }
}
