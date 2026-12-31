//! Interface gráfica do GT Files em Rune para Linux com Wayland.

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
mod sorting;
mod typeahead;
mod undo;

pub use self::app::GtApp;
use kit_rune::prelude::*;
use kit_rune::rune::{App, WheelCurve, WindowPlacement};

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
        // O jemalloc gerencia o Rust, mas o driver Vulkan também aloca pela glibc.
        // Permita ao Rune devolver páginas livres da glibc fora da thread da interface.
        .trim_c_heap_at_rest(true)
        // No Wayland, peça um quadro em voo. Com VSync, o Rune prefere FIFO
        // e deixa o compositor ditar o ritmo, inclusive fora de 120 Hz.
        .frame_latency(1)
        // A roda começa a mover a lista já nos primeiros quadros, sem mudar o alcance do passo.
        .wheel_curve(WheelCurve::CubicBezier(0.2, 0.3, 0.5, 1.0))
        .on_placement(GtApp::on_placement)
        .on_close_request(GtApp::on_close_request)
        .on_quit(GtApp::on_quit);
    match position {
        // O compositor Wayland decide a posição final. O tamanho em pontos já está em `spec`.
        Some(position) => window.window_placement(WindowPlacement {
            position,
            maximized,
            ..Default::default()
        }),
        None => window.maximized(maximized),
    }
}

fn is_rtx_4070(vendor: u32, name: &str) -> bool {
    let mut words = name.split_ascii_whitespace();
    vendor == 0x10de
        && words.any(|word| word.eq_ignore_ascii_case("RTX"))
        && words.next() == Some("4070")
}

/// Ponto de entrada da interface.
pub fn run() -> Result<(), String> {
    // Uma compilação de teste ao lado da versão instalada pode preservar
    // o atalho desta no menu do sistema.
    if option_env!("GT_NO_DESKTOP_INTEGRATION") != Some("1") {
        desktop::install_desktop_integration();
    }
    let settings = crate::app::settings_store::load_with_path();
    let state = crate::app::state::AppState::with_settings(settings);
    let mut app = GtApp::from_state(state);
    let prefs = &app.ctrl.state.settings;
    let location = crate::app::settings_store::history_location(
        prefs.history_dir.as_deref(),
        prefs.history_retention_days,
    );
    if let Err(e) = app.ctrl.start_history(location) {
        app.toast(
            tf!("Histórico indisponível. {e}", "History unavailable. {e}"),
            app::ToastKind::Error,
        );
    }
    let app = window(app);
    // O Rune mantém a abertura pela CPU e valida a compatibilidade com o Wayland.
    // Sem a 4070, ou com preferência explícita do usuário, vale a seleção do Rune.
    let app = if std::env::var_os("WGPU_POWER_PREF").is_none()
        && std::env::var_os("WGPU_ADAPTER_NAME").is_none()
    {
        app.gpu_adapter(|adapters| {
            adapters
                .iter()
                .position(|gpu| is_rtx_4070(gpu.vendor, &gpu.name))
        })
    } else {
        app
    };
    app.try_run()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::app::state::AppState;
    use crate::core::settings::{ExplorerSettings, Language};

    #[test]
    fn prefere_rtx_4070_sem_exigir_placa_dedicada() {
        assert!(is_rtx_4070(0x10de, "NVIDIA GeForce RTX 4070 Laptop GPU"));
        assert!(is_rtx_4070(0x10de, "GeForce RTX 4070"));
        assert!(!is_rtx_4070(0x10de, "NVIDIA GeForce RTX 4060"));
        assert!(!is_rtx_4070(0x10de, "RTX 40700"));
        assert!(!is_rtx_4070(0x8086, "RTX 4070"));
    }

    // O idioma é global. As janelas de teste compartilham o processo com testes que
    // conferem textos em português. O inglês roda em processo próprio em tests/i18n.rs.
    pub(super) fn test_window(mut settings: ExplorerSettings) -> App<GtApp> {
        settings.language = Language::Portuguese;
        let state = AppState::with_settings((settings, PathBuf::new()));
        window(GtApp::from_state(state))
    }

    #[test]
    fn a_janela_limita_a_fila_de_apresentacao() {
        let app = test_window(ExplorerSettings::default());
        assert_eq!(app.frame_latency, Some(1));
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
            assert!(!window.placement.centered);
            assert_eq!(place.content_size, (0, 0));
            assert_eq!(window.spec.size, (1000.0, 650.0));
        }
        assert!(
            test_window(saved(true, None))
                .placement
                .initial_placement
                .is_none()
        );
        assert!(!test_window(saved(false, None)).placement.centered);
    }
}
