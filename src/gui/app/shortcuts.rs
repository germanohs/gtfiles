//! Atalhos do explorador e navegação por teclado.
use eframe::egui::{self, Key, Modifiers};
use std::time::Instant;

use super::{GtApp, Modal, Page};

impl GtApp {
    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        self.drop_offscreen_rename(ctx);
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
        if consume(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
            self.page = Page::Search;
        }
        if consume(ctx, Modifiers::COMMAND, Key::Comma) {
            self.page = Page::Settings;
        }
        // Os demais atalhos são do explorador: em outra página agiriam numa pasta que não está na tela.
        if self.page != Page::Explorer {
            return;
        }
        self.tab_shortcuts(ctx);
        self.folder_shortcuts(ctx, typing);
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

        let in_list = self.nav_focus.is_none();
        self.clipboard_shortcuts(ctx);
        if consume(ctx, Modifiers::COMMAND, Key::A) {
            self.select_all();
        }
        // Enter, setas e letras são do botão que está com o foco.
        if typing {
            return;
        }
        self.item_shortcuts(ctx);
        if in_list {
            self.type_ahead_keys(ctx);
        }
        self.arrow_keys(ctx);
    }

    /// Editor de nome que saiu da tela (rolagem, outra página) perde o foco sem ver o clique fora;
    /// termina do mesmo jeito, cancelando, para não travar os atalhos.
    fn drop_offscreen_rename(&mut self, ctx: &egui::Context) {
        if self.rename.as_ref().is_some_and(|(_, _, focus)| !*focus) && !ctx.text_edit_focused() {
            self.rename = None;
            // O Esc que tirou o foco do editor só cancela o nome, sem limpar a seleção mais abaixo.
            ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }

    /// Endereço, busca e abas.
    fn tab_shortcuts(&mut self, ctx: &egui::Context) {
        if consume(ctx, Modifiers::COMMAND, Key::L) {
            self.edit_address();
        }
        if consume(ctx, Modifiers::COMMAND, Key::F) {
            self.focus_search = true;
        }
        if consume(ctx, Modifiers::COMMAND, Key::T) {
            let p = self.ctrl.state.active_tab().current_path.clone();
            self.open_tab(p);
        }
        if consume(ctx, Modifiers::COMMAND, Key::W) && self.ctrl.state.tabs().len() > 1 {
            let idx = self.ctrl.state.active_tab_index();
            self.close_tab(idx);
        }
        let tab_modifier = if cfg!(target_os = "macos") {
            Modifiers::CTRL
        } else {
            Modifiers::COMMAND
        };
        if consume(ctx, tab_modifier | Modifiers::SHIFT, Key::Tab) {
            self.cycle_tab(-1);
        }
        if consume(ctx, tab_modifier, Key::Tab) {
            self.cycle_tab(1);
        }
    }

    /// Pasta atual: recarregar, terminal, ocultos, nova pasta, navegação e propriedades.
    fn folder_shortcuts(&mut self, ctx: &egui::Context, typing: bool) {
        if consume(ctx, Modifiers::NONE, Key::F5)
            || (cfg!(target_os = "macos") && consume(ctx, Modifiers::COMMAND, Key::R))
        {
            self.reload_keep_selection();
        }
        if consume(ctx, Modifiers::SHIFT, Key::F4) {
            self.open_terminal_here();
        }
        // Cmd+H e Cmd+Tab pertencem ao macOS.
        let show_hidden = if cfg!(target_os = "macos") {
            consume(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::Period)
        } else {
            consume(ctx, Modifiers::COMMAND, Key::H)
        };
        if show_hidden {
            let v = !self.ctrl.state.show_hidden;
            self.set_show_hidden(v);
        }
        if consume(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::N) {
            self.modal = Some(Modal::new_folder());
        }
        if consume(ctx, Modifiers::ALT, Key::ArrowLeft) {
            self.nav_back();
        }
        if consume(ctx, Modifiers::ALT, Key::ArrowRight) {
            self.nav_forward();
        }
        if consume(ctx, Modifiers::ALT, Key::ArrowUp)
            || (cfg!(target_os = "macos")
                && !typing
                && consume(ctx, Modifiers::COMMAND, Key::ArrowUp))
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
        if consume(ctx, Modifiers::ALT, Key::Enter)
            || (cfg!(target_os = "macos") && !typing && consume(ctx, Modifiers::COMMAND, Key::I))
        {
            let paths = self.selected_paths();
            self.open_properties(paths);
        }
    }

    /// Recortar, copiar, colar e desfazer. Com foco no painel esquerdo, valem para a pasta focada.
    fn clipboard_shortcuts(&mut self, ctx: &egui::Context) {
        // translate_clipboard_keys já separou os atalhos de texto dos de arquivos.
        let (ev_copy, ev_cut, ev_paste) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)),
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        let k_undo = consume(ctx, Modifiers::COMMAND, Key::Z);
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
    }

    /// Teclas que agem nos itens selecionados.
    fn item_shortcuts(&mut self, ctx: &egui::Context) {
        if consume(ctx, Modifiers::NONE, Key::Delete) {
            self.request_delete(false);
        }
        if consume(ctx, Modifiers::NONE, Key::F2) {
            self.begin_rename_selected();
        }
        if consume(ctx, Modifiers::NONE, Key::Backspace) {
            self.nav_up();
        }
        if consume(ctx, Modifiers::NONE, Key::Enter) {
            self.open_selected();
        }
        if consume(ctx, Modifiers::NONE, Key::Escape) {
            if self.ctrl.state.is_searching {
                self.ctrl.cancel_search();
            } else {
                self.clear_selection();
            }
        }
    }

    /// Busca por digitação: letras sem Ctrl/Alt posicionam no item que começa com elas.
    fn type_ahead_keys(&mut self, ctx: &egui::Context) {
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
        if !typed.is_empty() {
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
    }

    /// Navegação por setas na lista. Cada tecla vale com o `Shift` do instante em que foi apertada:
    /// em um quadro lento chegam várias juntas, e no fim dele o `Shift` pode já estar solto.
    fn arrow_keys(&mut self, ctx: &egui::Context) {
        let Some(last) = self.ctrl.state.visible.len().checked_sub(1) else {
            return;
        };
        let keys: Vec<(Key, bool)> = ctx.input(|i| {
            let pressed = i.events.iter().filter_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, modifiers.shift)),
                _ => None,
            });
            pressed.collect()
        });
        let mut extend_to = None;
        for (key, shift) in keys {
            let cur = self.cursor_row.unwrap_or(0).min(last);
            let row = match key {
                Key::ArrowDown if self.cursor_row.is_none() => 0,
                Key::ArrowDown => (cur + 1).min(last),
                Key::ArrowUp => cur.saturating_sub(1),
                Key::PageDown => (cur + 20).min(last),
                Key::PageUp => cur.saturating_sub(20),
                Key::Home => 0,
                Key::End => last,
                _ => continue,
            };
            extend_to = shift.then_some(row);
            if shift {
                self.cursor_row = Some(row);
            } else {
                self.select_row(row, false, false);
            }
            self.scroll_to_row = Some(row);
        }
        // Uma vez só, no fim: em listas enormes, refazer a faixa a cada tecla travaria a janela.
        if let Some(row) = extend_to {
            self.select_row(row, true, false);
        }
    }
}

fn consume(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(modifiers, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(ctx: &egui::Context) -> GtApp {
        let state = crate::app::state::AppState::with_settings(Default::default());
        GtApp::from_state(&eframe::CreationContext::_new_kittest(ctx.clone()), state)
    }

    fn press(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn frame(ctx: &egui::Context, app: &mut GtApp, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.handle_shortcuts(ui.ctx()));
        out.textures_delta.clear();
    }

    #[test]
    fn editor_de_nome_fora_da_tela_nao_trava_os_atalhos() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        // Ainda esperando a linha aparecer para pedir o foco: continua aberto.
        app.rename = Some((0, "a".into(), true));
        frame(&ctx, &mut app, vec![]);
        assert!(app.rename.is_some());
        // Já mostrado e sem foco (a linha saiu da tela): termina como um clique fora.
        app.rename = Some((0, "a".into(), false));
        frame(&ctx, &mut app, vec![]);
        assert!(app.rename.is_none());
        // O Esc que fecha o editor não limpa a seleção.
        app.rename = Some((0, "a".into(), false));
        app.selected.insert(0);
        frame(&ctx, &mut app, vec![press(Key::Escape, Modifiers::NONE)]);
        assert!(app.rename.is_none());
        assert!(app.selected.contains(&0));
    }

    #[test]
    fn setas_no_mesmo_quadro_valem_cada_uma_com_o_seu_shift() {
        let ctx = egui::Context::default();
        let mut app = app(&ctx);
        app.ctrl.state.visible = std::sync::Arc::new((0..9).collect());
        let down = || press(Key::ArrowDown, Modifiers::NONE);
        let shift = |key| press(key, Modifiers::SHIFT);
        // `RawInput::modifiers` fica vazio: no fim do quadro o Shift já está solto.
        for (events, expected) in [
            (vec![down(), down()], 1..=1),
            (vec![shift(Key::ArrowDown), shift(Key::ArrowDown)], 1..=3),
            (vec![shift(Key::ArrowDown), down()], 5..=5),
            (vec![shift(Key::Home)], 0..=5),
        ] {
            frame(&ctx, &mut app, events);
            assert!(app.selected.iter().copied().eq(expected));
        }
    }
}
