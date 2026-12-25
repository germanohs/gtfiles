//! Interface gráfica do GT Files 4 (egui/eframe). O motor de desenho é escolhido na compilação,
//! no `Cargo.toml`: OpenGL no Linux (Wayland e X11) e no macOS, DirectX 12 no Windows.

/// O mesmo modificador que o egui entrega como Modifiers::COMMAND.
#[cfg(target_os = "macos")]
macro_rules! command_label {
    () => {
        "Cmd+"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! command_label {
    () => {
        "Ctrl+"
    };
}

macro_rules! shortcut {
    ($keys:literal) => {
        concat!(command_label!(), $keys)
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
mod dragdrop;
mod drive;
mod filelist;
mod modals;
#[cfg(target_os = "linux")]
mod native_drag;
mod network_dialog;
mod pages;
mod properties;
mod share;
mod sidebar;
mod typeahead;
mod undo;
mod update;

use eframe::egui;
use std::io::Cursor;
use std::sync::Arc;

pub use self::app::GtApp;
pub(crate) use self::desktop::running_on_x11;
use crate::build_info;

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
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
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
    static ICON: std::sync::OnceLock<Arc<egui::IconData>> = std::sync::OnceLock::new();
    Arc::clone(ICON.get_or_init(|| Arc::new(decode_png(desktop::ICON_128).unwrap_or_default())))
}

/// Ponto de entrada da interface.
pub fn run() -> eframe::Result {
    desktop::install_desktop_integration();
    let (settings, config_path) = crate::app::settings_store::load_with_path();
    crate::i18n::set(settings.language.lang());
    let title = format!("{} · {}", build_info::APP_NAME, build_info::version_line());
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id(desktop::APP_ID)
        // `FLUENT_SIZE=LARGURAxALTURA` testa outros tamanhos sem mexer nas preferências.
        .with_inner_size(crate::fluent::initial_size([
            settings
                .window_width
                .clamp(crate::core::settings::MIN_WINDOW_WIDTH, 7680) as f32,
            settings
                .window_height
                .clamp(crate::core::settings::MIN_WINDOW_HEIGHT, 4320) as f32,
        ]))
        .with_min_inner_size([
            crate::core::settings::MIN_WINDOW_WIDTH as f32,
            crate::core::settings::MIN_WINDOW_HEIGHT as f32,
        ])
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
        clipboard_shortcuts: false,
        event_loop_builder: desktop::event_loop_hook(settings.window_use_x11),
        ..Default::default()
    };
    let state = crate::app::state::AppState::with_settings((settings, config_path));
    eframe::run_native(
        build_info::APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(GtApp::from_state(cc, state)))),
    )
}

/// Teclas de copiar, recortar e colar → eventos do egui (com `clipboard_shortcuts: false`).
/// Chamar no início de cada janela, antes de desenhar os campos.
pub(crate) fn translate_clipboard_keys(ctx: &egui::Context) {
    let in_text = ctx.text_edit_focused();
    let paste_text = ctx.input_mut(|i| translate_clipboard_events(&mut i.events, in_text));
    if paste_text {
        // O texto chega como `Event::Paste` no próximo quadro.
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// Colar fora de um campo de texto vira `Paste` vazio: quem cola arquivos lê a área de
/// transferência por conta própria. Devolve `true` se é para colar texto no campo em uso.
fn translate_clipboard_events(events: &mut Vec<egui::Event>, in_text: bool) -> bool {
    use egui::{Event, Key};
    let mut paste_text = false;
    events.retain_mut(|e| {
        let Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } = e
        else {
            return true;
        };
        let new = match key {
            Key::Copy => Event::Copy,
            Key::C if m.command_only() => Event::Copy,
            Key::Insert if m.ctrl => Event::Copy,
            Key::Cut => Event::Cut,
            Key::X if m.command_only() => Event::Cut,
            Key::Delete if m.shift && (in_text || cfg!(windows)) => Event::Cut,
            Key::Paste => Event::Paste(String::new()),
            Key::V if m.command_only() => Event::Paste(String::new()),
            Key::Insert if m.shift => Event::Paste(String::new()),
            _ => return true,
        };
        if in_text && matches!(new, Event::Paste(_)) {
            paste_text = true;
            return false;
        }
        *e = new;
        true
    });
    paste_text
}

// ── Tema (kit `fluent`, padrão WinUI 3) ──
const PHOSPHOR: &[u8] = include_bytes!("../assets/fonts/Phosphor.ttf");

fn kit_mode(mode: crate::core::settings::ThemeMode) -> crate::fluent::ThemeMode {
    use crate::core::settings::ThemeMode;
    match mode {
        ThemeMode::System => crate::fluent::ThemeMode::System,
        ThemeMode::Light => crate::fluent::ThemeMode::Light,
        ThemeMode::Dark => crate::fluent::ThemeMode::Dark,
    }
}

/// Uma vez, em `GtApp::from_state`: fontes, ícones (regular e preenchido), tema e destaque.
pub(crate) fn install_theme(ctx: &egui::Context, mode: crate::core::settings::ThemeMode) {
    crate::fluent::install(
        ctx,
        kit_mode(mode),
        crate::fluent::ACCENT_BLUE,
        Some(PHOSPHOR),
    );
    crate::fluent::install_fill_icons(ctx);
    ctx.add_font_provider(Arc::new(rtl_font));
}

/// Fonte do sistema para hebraico e árabe. O egui só pergunta quando nenhuma fonte instalada tem
/// a letra e põe a fonte achada no fim da família que pediu, sem trocar as outras.
fn rtl_font(request: &egui::FallbackRequest<'_>) -> Option<egui::FontInsert> {
    // Lida uma vez por escrita: o egui pergunta de novo para cada família e cada letra que faltar.
    static FONTS: [std::sync::OnceLock<Option<egui::FontInsert>>; 2] =
        [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    // shortcut: só hebraico e árabe, ligar `system_fonts` do eframe se outras escritas precisarem.
    let c = request
        .cluster
        .chars()
        .next()
        .filter(|&c| controls::is_rtl(c))?;
    let hebrew = c <= '\u{05FF}' || ('\u{FB1D}'..='\u{FB4F}').contains(&c);
    FONTS[usize::from(!hebrew)]
        .get_or_init(|| {
            let path = desktop::script_font(if hebrew { "he" } else { "ar" })?;
            let data = egui::FontData::from_owned(std::fs::read(&path).ok()?);
            Some(egui::FontInsert::new(
                &path.to_string_lossy(),
                data,
                Vec::new(),
            ))
        })
        .clone()
}

impl GtApp {
    fn apply_theme(&self, ctx: &egui::Context, mode: crate::core::settings::ThemeMode) {
        crate::fluent::set_theme(ctx, kit_mode(mode), self.accent_base);
    }

    fn poll_system_accent(&mut self, ctx: &egui::Context) {
        if let Some(Ok(Some(color))) = self.accent_request.take_result()
            && color != self.accent_base
        {
            self.accent_base = color;
            // Preserve o tema corrente, inclusive FLUENT_THEME e o de uma captura automática.
            let mode = match ctx.options(|o| o.theme_preference) {
                egui::ThemePreference::Light => crate::fluent::ThemeMode::Light,
                egui::ThemePreference::Dark => crate::fluent::ThemeMode::Dark,
                egui::ThemePreference::System => crate::fluent::ThemeMode::System,
            };
            crate::fluent::set_theme(ctx, mode, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn command_do_mac_funciona_com_arquivos_e_texto() {
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let mut files = vec![key(Key::C, cmd), key(Key::X, cmd), key(Key::V, cmd)];
        assert!(!translate_clipboard_events(&mut files, false));
        assert_eq!(
            files,
            vec![Event::Copy, Event::Cut, Event::Paste(String::new())]
        );
        let mut text = vec![key(Key::V, cmd)];
        assert!(translate_clipboard_events(&mut text, true));
        assert!(text.is_empty());
    }

    #[test]
    fn atalhos_especiais_nao_viram_copia_de_arquivo() {
        let mods = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
        let keys = vec![key(Key::C, mods), key(Key::D, mods)];
        let mut events = keys.clone();
        assert!(!translate_clipboard_events(&mut events, false));
        assert_eq!(events, keys);
    }

    #[test]
    fn teclas_de_copiar_e_colar_viram_eventos_mesmo_sem_texto_na_area() {
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let keys = || {
            vec![
                key(Key::C, ctrl),
                key(Key::X, ctrl),
                key(Key::V, ctrl),
                key(Key::V, Modifiers::NONE),
            ]
        };

        let mut ev = keys();
        assert!(!translate_clipboard_events(&mut ev, false));
        assert_eq!(
            ev,
            vec![
                Event::Copy,
                Event::Cut,
                Event::Paste(String::new()),
                key(Key::V, Modifiers::NONE)
            ]
        );

        // Num campo de texto, o Ctrl+V pede o texto ao sistema e não cola arquivos.
        let mut ev = keys();
        assert!(translate_clipboard_events(&mut ev, true));
        assert_eq!(
            ev,
            vec![Event::Copy, Event::Cut, key(Key::V, Modifiers::NONE)]
        );
    }
}
