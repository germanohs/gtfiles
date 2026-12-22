//! Atalhos do explorador e navegação por teclado.
use eframe::egui::{self, Key, Modifiers};
use std::time::Instant;

use super::{GtApp, Modal, Page};

impl GtApp {
    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Editor de nome que saiu da tela (rolagem, outra página) perde o foco sem ver o clique fora;
        // termina do mesmo jeito, cancelando, para não travar os atalhos.
        if self.rename.as_ref().is_some_and(|(_, _, focus)| !*focus) && !ctx.text_edit_focused() {
            self.rename = None;
            // O Esc que tirou o foco do editor só cancela o nome, sem limpar a seleção mais abaixo.
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
        // Com um diálogo aberto nenhum atalho age por trás dele (a pasta atual não muda sob o diálogo).
        if self.modal.is_some()
            || (self.ctrl.state.is_loading && !self.ctrl.state.all_items.is_empty())
        {
            return;
        }
        if self.item_drag_active() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.cancel_item_drag();
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        let consume = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));

        if consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
            self.page = Page::Search;
        }
        if consume(Modifiers::COMMAND, Key::Comma) {
            self.page = Page::Settings;
        }
        // Os demais atalhos são do explorador: em outra página agiriam numa pasta que não está na tela.
        if self.page != Page::Explorer {
            return;
        }
        if consume(Modifiers::COMMAND, Key::L) {
            self.edit_address();
        }
        if consume(Modifiers::COMMAND, Key::F) {
            self.focus_search = true;
        }
        if consume(Modifiers::COMMAND, Key::T) {
            let p = self.ctrl.state.active_tab().current_path.clone();
            self.open_tab(p);
        }
        if consume(Modifiers::COMMAND, Key::W) && self.ctrl.state.tabs().len() > 1 {
            let idx = self.ctrl.state.active_tab_index();
            self.close_tab(idx);
        }
        let tab_modifier = if cfg!(target_os = "macos") {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        if consume(tab_modifier | Modifiers::SHIFT, Key::Tab) {
            self.cycle_tab(-1);
        }
        if consume(tab_modifier, Key::Tab) {
            self.cycle_tab(1);
        }
        if consume(Modifiers::NONE, Key::F5)
            || (cfg!(target_os = "macos") && consume(Modifiers::COMMAND, Key::R))
        {
            self.reload_keep_selection();
        }
        if consume(Modifiers::SHIFT, Key::F4) {
            self.open_terminal_here();
        }
        // Cmd+H e Cmd+Tab pertencem ao macOS.
        let show_hidden = if cfg!(target_os = "macos") {
            consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::Period)
        } else {
            consume(Modifiers::COMMAND, Key::H)
        };
        if show_hidden {
            let v = !self.ctrl.state.show_hidden;
            self.set_show_hidden(v);
        }
        if consume(Modifiers::COMMAND | Modifiers::SHIFT, Key::N) {
            self.modal = Some(Modal::new_folder());
        }
        if consume(Modifiers::ALT, Key::ArrowLeft) {
            self.nav_back();
        }
        if consume(Modifiers::ALT, Key::ArrowRight) {
            self.nav_forward();
        }
        if consume(Modifiers::ALT, Key::ArrowUp)
            || (cfg!(target_os = "macos") && !typing && consume(Modifiers::COMMAND, Key::ArrowUp))
        {
            self.nav_up();
        }
        // Botões laterais do mouse (voltar/avançar).
        let (b1, b2) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if b1 {
            self.nav_back();
        }
        if b2 {
            self.nav_forward();
        }
        if consume(Modifiers::ALT, Key::Enter)
            || (cfg!(target_os = "macos") && !typing && consume(Modifiers::COMMAND, Key::I))
        {
            let paths = self.selected_paths();
            self.open_properties(paths);
        }

        if typing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.address_edit = None;
        }
        if ctx.text_edit_focused() || self.rename.is_some() {
            return;
        }
        if ctx.input(|i| {
            i.events.iter().any(|event| {
                matches!(event,
                    egui::Event::Key { key: Key::C, modifiers, pressed: true, repeat: false, .. }
                        if modifiers.command && modifiers.shift && !modifiers.alt
                )
            })
        }) {
            let paths = self
                .nav_focus
                .clone()
                .map_or_else(|| self.selected_paths(), |p| vec![p]);
            self.copy_path_text(ctx, &paths);
            return;
        }

        // translate_clipboard_keys já separou os atalhos de texto dos de arquivos.
        let (ev_copy, ev_cut, ev_paste) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)),
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        let k_undo = consume(Modifiers::COMMAND, Key::Z);
        let nav = self.nav_focus.clone();
        if ev_copy {
            match nav.clone() {
                Some(p) => self.put_paths_on_clipboard(vec![p], false),
                None => self.copy_selection_to_clipboard(),
            }
        }
        if ev_cut {
            match nav.clone() {
                Some(p) => self.put_paths_on_clipboard(vec![p], true),
                None => self.cut_selection_to_clipboard(),
            }
        }
        if ev_paste {
            // Com foco no painel esquerdo, cola DENTRO da pasta focada.
            self.paste_into(ctx, nav.clone(), false);
        }
        if k_undo {
            self.undo_last(ctx);
        }
        if consume(Modifiers::COMMAND, Key::A) {
            self.select_all();
        }
        // Enter, setas e letras são do botão que está com o foco.
        if typing {
            return;
        }
        if consume(Modifiers::NONE, Key::Delete) {
            self.request_delete(false);
        }
        if consume(Modifiers::NONE, Key::F2) {
            self.begin_rename_selected();
        }
        if consume(Modifiers::NONE, Key::Backspace) {
            self.nav_up();
        }
        if consume(Modifiers::NONE, Key::Enter) {
            self.open_selected();
        }
        if consume(Modifiers::NONE, Key::Escape) {
            if self.ctrl.state.is_searching {
                self.ctrl.cancel_search();
            } else {
                self.clear_selection();
            }
        }
        // Busca por digitação: letras sem Ctrl/Alt posicionam no item que começa com elas.
        let typed: String = ctx.input(|i| {
            if i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command {
                return String::new();
            }
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        });
        if !typed.is_empty() && nav.is_none() {
            let st = &self.ctrl.state;
            let found = self.type_ahead.push(
                &typed,
                Instant::now(),
                st.visible.len(),
                self.cursor_row,
                |row| st.all_items[st.visible[row]].name.as_str(),
            );
            if let Some(row) = found {
                self.select_row(row, false, false);
                self.scroll_to_row = Some(row);
            }
        }
        // Navegação por setas na lista.
        let n = self.ctrl.state.visible.len();
        if n > 0 {
            let shift = ctx.input(|i| i.modifiers.shift);
            let mut moved: Option<usize> = None;
            let cur = self.cursor_row.unwrap_or(0).min(n - 1);
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) {
                    moved = Some(if self.cursor_row.is_none() {
                        0
                    } else {
                        (cur + 1).min(n - 1)
                    });
                } else if i.key_pressed(Key::ArrowUp) {
                    moved = Some(cur.saturating_sub(1));
                } else if i.key_pressed(Key::PageDown) {
                    moved = Some((cur + 20).min(n - 1));
                } else if i.key_pressed(Key::PageUp) {
                    moved = Some(cur.saturating_sub(20));
                } else if i.key_pressed(Key::Home) {
                    moved = Some(0);
                } else if i.key_pressed(Key::End) {
                    moved = Some(n - 1);
                }
            });
            if let Some(row) = moved {
                self.select_row(row, shift, false);
                self.scroll_to_row = Some(row);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_de_nome_fora_da_tela_nao_trava_os_atalhos() {
        let ctx = egui::Context::default();
        let state = crate::app::state::AppState::with_settings(Default::default());
        let mut app = GtApp::from_state(&eframe::CreationContext::_new_kittest(ctx.clone()), state);
        let frame = |app: &mut GtApp, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.handle_shortcuts(ui.ctx()));
            out.textures_delta.clear();
        };
        // Ainda esperando a linha aparecer para pedir o foco: continua aberto.
        app.rename = Some((0, "a".into(), true));
        frame(&mut app, vec![]);
        assert!(app.rename.is_some());
        // Já mostrado e sem foco (a linha saiu da tela): termina como um clique fora.
        app.rename = Some((0, "a".into(), false));
        frame(&mut app, vec![]);
        assert!(app.rename.is_none());
        // O Esc que fecha o editor não limpa a seleção.
        app.rename = Some((0, "a".into(), false));
        app.selected.insert(0);
        let esc = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![esc]);
        assert!(app.rename.is_none());
        assert!(app.selected.contains(&0));
    }
}
