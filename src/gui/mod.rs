//! Interface gráfica do GT Files 4 (egui/eframe, OpenGL via glow, Wayland e X11).
mod app;
mod desktop;
mod dragdrop;
mod filelist;
pub(crate) mod icons;
mod modals;
mod pages;
mod share;
mod sidebar;
mod typeahead;
mod undo;
mod windows;

use crate::build_info;
use eframe::egui;
use std::io::Cursor;
use std::sync::Arc;

pub use app::GtApp;

fn decode_png(bytes: &[u8]) -> Option<egui::IconData> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}

pub(crate) fn app_icon() -> Arc<egui::IconData> {
    Arc::new(decode_png(desktop::ICON_128).unwrap_or_default())
}

/// No Wayland nativo o compositor (KWin, Mutter…) NÃO permite ao aplicativo ler nem definir a
/// posição da própria janela — só o tamanho. Para lembrar X/Y, a janela abre via X11 (XWayland)
/// sempre que houver um display X. `GT_WAYLAND=1` (ou a opção em Preferências) força Wayland nativo.
fn x11_event_loop_hook(prefer_x11: bool) -> Option<eframe::EventLoopBuilderHook> {
    let force_wayland = std::env::var("GT_WAYLAND").is_ok_and(|v| v == "1");
    let has_x_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    if force_wayland || !prefer_x11 || !has_x_display {
        return None;
    }
    Some(Box::new(|builder| {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }))
}

/// `true` quando a janela está rodando em X11/XWayland (posição pode ser salva/restaurada).
pub(crate) fn running_on_x11(prefer_x11: bool) -> bool {
    let force_wayland = std::env::var("GT_WAYLAND").is_ok_and(|v| v == "1");
    let has_x_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    !has_wayland || (prefer_x11 && has_x_display && !force_wayland)
}

/// Ponto de entrada da interface.
pub fn run() -> eframe::Result {
    desktop::install_desktop_integration();
    let settings = crate::app::settings_store::load_settings();
    crate::i18n::set(settings.language.lang());
    let title = format!(
        "{} · {}",
        build_info::APP_NAME,
        build_info::version_line()
    );
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id(desktop::APP_ID)
        // `FLUENT_SIZE=LARGURAxALTURA` testa outros tamanhos sem mexer nas preferências.
        .with_inner_size(crate::fluent::initial_size([
            settings.window_width.clamp(crate::core::settings::MIN_WINDOW_WIDTH, 7680) as f32,
            settings.window_height.clamp(crate::core::settings::MIN_WINDOW_HEIGHT, 4320) as f32,
        ]))
        .with_min_inner_size([crate::core::settings::MIN_WINDOW_WIDTH as f32, crate::core::settings::MIN_WINDOW_HEIGHT as f32])
        .with_icon(app_icon());
    if settings.window_maximized {
        viewport = viewport.with_maximized(true);
    }
    if let (Some(x), Some(y)) = (settings.window_x, settings.window_y) {
        viewport = viewport.with_position([x as f32, y as f32]);
    }
    let options = eframe::NativeOptions {
        viewport,
        multisampling: 0,
        event_loop_builder: x11_event_loop_hook(settings.window_use_x11),
        ..Default::default()
    };
    eframe::run_native(
        build_info::APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(GtApp::new(cc)))),
    )
}

// ── Tema (kit `fluent`, padrão WinUI 3) ──
const PHOSPHOR: &[u8] = include_bytes!("../../assets/fonts/Phosphor.ttf");

fn kit_mode(mode: crate::core::settings::ThemeMode) -> crate::fluent::ThemeMode {
    use crate::core::settings::ThemeMode;
    match mode {
        ThemeMode::System => crate::fluent::ThemeMode::System,
        ThemeMode::Light => crate::fluent::ThemeMode::Light,
        ThemeMode::Dark => crate::fluent::ThemeMode::Dark,
    }
}

/// Cor de destaque do sistema (lida uma vez, via portal XDG) ou o azul do Windows.
fn accent_base() -> egui::Color32 {
    static ACCENT: std::sync::OnceLock<egui::Color32> = std::sync::OnceLock::new();
    *ACCENT.get_or_init(|| crate::fluent::system_accent().unwrap_or(crate::fluent::ACCENT_BLUE))
}

/// Uma vez, em `GtApp::new`: fontes, ícones (regular e preenchido), tema e destaque.
pub(crate) fn install_theme(ctx: &egui::Context, mode: crate::core::settings::ThemeMode) {
    crate::fluent::install(ctx, kit_mode(mode), accent_base(), Some(PHOSPHOR));
    crate::fluent::install_fill_icons(ctx);
}

/// Só quando o usuário troca o tema (recria os estilos).
pub(crate) fn apply_theme(ctx: &egui::Context, mode: crate::core::settings::ThemeMode) {
    crate::fluent::set_theme(ctx, kit_mode(mode), accent_base());
}
