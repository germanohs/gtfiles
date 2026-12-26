//! Interface gráfica do GT Files em Rune, com o kit de `vendor/kit-rune` (Linux em Wayland e
//! Windows).

macro_rules! shortcut {
    ($keys:literal) => {
        concat!("Ctrl+", $keys)
    };
    ($pt:literal, $en:literal, $keys:literal) => {
        if crate::i18n::is_en() {
            concat!($en, " (", shortcut!($keys), ")")
        } else {
            concat!($pt, " (", shortcut!($keys), ")")
        }
    };
}

mod app;
mod background;
mod controls;
mod desktop;
mod details;
mod dragdrop;
mod filelist;
mod icons;
mod menus;
mod modals;
mod network_dialog;
mod pages;
mod properties;
mod share;
mod sidebar;
mod typeahead;
mod undo;

pub use self::app::GtApp;
use kit_rune::prelude::*;
use kit_rune::rune::{App, WindowPlacement};

use crate::build_info;
use crate::core::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH};

/// A janela com o estado `app`, pronta para abrir (ou para um teste).
pub(crate) fn window(app: GtApp) -> App<GtApp> {
    let settings = &app.ctrl.state.settings;
    let size = (
        settings.window_width.clamp(MIN_WINDOW_WIDTH, 7680) as f32,
        settings.window_height.clamp(MIN_WINDOW_HEIGHT, 4320) as f32,
    );
    let position = settings.window_x.zip(settings.window_y);
    let maximized = settings.window_maximized;
    let title = format!("{} · {}", build_info::APP_NAME, build_info::version_line());
    let spec = AppSpec {
        title: title.into(),
        size,
        min_size: Some((MIN_WINDOW_WIDTH as f32, MIN_WINDOW_HEIGHT as f32)),
        setup: Some(GtApp::connect),
        on_key: Some(GtApp::on_key),
        ..spec("GT Files")
    };
    let window = app_from(spec, desktop::APP_ID, app)
        .on_placement(GtApp::on_placement)
        .on_close_request(GtApp::on_close_request)
        .on_quit(GtApp::on_quit);
    match position {
        // Vai sem o tamanho, que aqui o Windows leria em pixels: vale o de `spec`, em pontos. No
        // Wayland quem escolhe a posição é o sistema.
        Some(position) => window.window_placement(WindowPlacement {
            position,
            maximized,
            ..Default::default()
        }),
        None => window.maximized(maximized),
    }
}

/// Ponto de entrada da interface.
pub fn run() -> Result<(), String> {
    desktop::install_desktop_integration();
    // O recurso 1 é o ícone que o `build.rs` põe no executável.
    #[cfg(windows)]
    kit_rune::rune::set_app_icon_resource(1);
    let settings = crate::app::settings_store::load_with_path();
    let state = crate::app::state::AppState::with_settings(settings);
    window(GtApp::from_state(state)).try_run()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::app::state::AppState;
    use crate::core::settings::{ExplorerSettings, Language};

    // O idioma é global. As janelas de teste compartilham o processo com testes que
    // conferem textos em português. O inglês roda em processo próprio em tests/i18n.rs.
    pub(super) fn test_window(mut settings: ExplorerSettings) -> App<GtApp> {
        settings.language = Language::Portuguese;
        let state = AppState::with_settings((settings, PathBuf::new()));
        window(GtApp::from_state(state))
    }

    #[test]
    fn a_janela_volta_maximizada_no_lugar_e_com_o_tamanho_em_pontos() {
        let saved = |window_maximized, window_x| ExplorerSettings {
            window_width: 1000,
            window_height: 650,
            window_x,
            window_y: Some(-30),
            window_maximized,
            ..Default::default()
        };
        for maximized in [true, false] {
            let window = test_window(saved(maximized, Some(40)));
            let place = window.placement.initial_placement.unwrap();
            assert_eq!(place.position, (40, -30));
            assert_eq!(place.maximized, maximized);
            // Com um tamanho aqui, o Windows o leria em pixels e a janela encolheria.
            assert_eq!(place.content_size, (0, 0));
            assert_eq!(window.spec.size, (1000.0, 650.0));
        }
        assert!(
            test_window(saved(true, None))
                .placement
                .initial_placement
                .is_none()
        );
    }
}
