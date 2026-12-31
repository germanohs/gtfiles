//! Fim da sessão: pedido de fechar, o que é gravado e a saída.
use kit_rune::prelude::*;
use kit_rune::rune::{CloseResponse, WindowPlacement};

use super::{GtApp, ToastKind};
use crate::core::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, ThemeMode};
use crate::gui::modals::Modal;

impl GtApp {
    /// Fechar com operações em andamento pede confirmação.
    pub(in crate::gui) fn on_close_request(&mut self, _: &mut Tx) -> CloseResponse {
        if self.undo.busy() {
            self.close_after_edit = true;
            self.toast(
                t!(
                    "Aguardando o fim da edição…",
                    "Waiting for the edit to finish…"
                ),
                ToastKind::Info,
            );
        } else if self.ctrl.state.has_running_operations() {
            self.modal = Some(Modal::ConfirmQuit);
        } else {
            return CloseResponse::Close;
        }
        CloseResponse::Defer
    }

    /// Fecha a janela quando termina aquilo por que o pedido de fechar esperava.
    pub(super) fn close_when_idle(&mut self, tx: &mut Tx) {
        let cancelling =
            self.ctrl.state.close_after_cancel && !self.ctrl.state.has_running_operations();
        let edited = self.close_after_edit && !self.undo.busy();
        if cancelling && !self.undo.busy() {
            tx.close_window();
        } else if edited {
            self.close_after_edit = false;
            // Uma operação pode ter começado enquanto a edição terminava.
            if self.on_close_request(tx) == CloseResponse::Close {
                tx.close_window();
            }
        }
    }

    /// A janela vai fechar: cancela o que sobrou e grava as preferências.
    pub(in crate::gui) fn on_quit(&mut self, tx: &mut Tx) {
        self.ctrl.state.cancel_all_operations();
        if let Some(cancel) = self.ctrl.state.nav_cancel.take() {
            cancel.cancel();
        }
        self.cancel_properties();
        // Uma captura de tela não altera as preferências da pessoa.
        if !kit_rune::rune::is_headless() {
            self.remember_window(tx);
            self.remember_session();
            self.ctrl.state.save_settings();
        }
        // O processo termina logo depois: espera a última gravação.
        self.ctrl.state.finish_settings_writer();
        // A fila do histórico inclui o resultado que provocou o fechamento.
        drop(self.ctrl.history.take());
    }

    pub(in crate::gui) fn on_placement(&mut self, at: WindowPlacement, _tx: &mut Tx) -> bool {
        if !(at.maximized || at.minimized || at.full_screen) {
            self.position = Some(at.position);
        }
        false
    }

    /// Maximizada ou em tela cheia, ficam o tamanho e o lugar de quando estava solta.
    fn remember_window(&mut self, tx: &Tx) {
        let (w, h) = self.normal_size.get();
        let (w, h) = (w.round() as i32, h.round() as i32);
        let settings = &mut self.ctrl.state.settings;
        settings.window_maximized = tx.window_maximized();
        if w >= MIN_WINDOW_WIDTH && h >= MIN_WINDOW_HEIGHT {
            (settings.window_width, settings.window_height) = (w, h);
        }
        if let Some((x, y)) = self.position {
            (settings.window_x, settings.window_y) = (Some(x), Some(y));
        }
    }

    /// Leva para as preferências o tema, a cor e o idioma escolhidos em Configurações.
    pub(super) fn sync_appearance(&mut self) {
        use crate::core::settings::Language as Saved;
        let settings = &mut self.ctrl.state.settings;
        let theme = match self.ui.scheme() {
            ColorScheme::Light => ThemeMode::Light,
            ColorScheme::Dark => ThemeMode::Dark,
            _ => ThemeMode::System,
        };
        let language = match self.ui.language() {
            Language::Portuguese => Saved::Portuguese,
            Language::English => Saved::English,
            Language::System => Saved::System,
        };
        let (accent, now) = (self.ui.accent(), (theme, language));
        if now == (settings.theme_mode, settings.language) && accent == settings.accent_color {
            return;
        }
        (settings.theme_mode, settings.language) = now;
        settings.accent_color = accent;
        crate::i18n::set(language.lang());
        self.ctrl.state.save_settings();
    }
}

#[cfg(test)]
mod tests {
    use crate::gui::app::tests::{Folder, open};

    #[test]
    fn maximizada_a_janela_guarda_o_tamanho_de_antes() {
        let dir = Folder::new("tamanho");
        let mut rt = open(&dir.0, (1000.0, 650.0), true);
        let mut saved = |size: (f32, f32), maximized: bool, full_screen: bool| {
            rt.set_maximized(maximized);
            rt.set_full_screen(full_screen);
            rt.set_viewport(size, 1.0);
            rt.frame(1.0 / 60.0);
            rt.update(|s, tx| s.remember_window(tx));
            let at = &rt.state.ctrl.state.settings;
            (at.window_width, at.window_height, at.window_maximized)
        };
        assert_eq!(saved((1100.0, 700.0), false, false), (1100, 700, false));
        assert_eq!(saved((1600.0, 900.0), true, false), (1100, 700, true));
        assert_eq!(saved((1600.0, 900.0), false, true), (1100, 700, false));
        assert_eq!(saved((900.0, 600.0), false, false), (900, 600, false));
    }
}
