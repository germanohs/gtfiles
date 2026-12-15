//! Estado global do tema (claro/escuro + cor de destaque), fontes e mapeamento
//! dos tokens para `egui::Style`. Leitura por átomos: `pal()` e `accent()` custam
//! nanossegundos e podem ser chamados em todo widget, todo frame.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin,
    RichText, Shadow, Stroke, TextStyle, Theme, ThemePreference, Vec2,
    epaint::text::VariationCoords,
};

use super::tokens::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

static DARK_MODE: AtomicBool = AtomicBool::new(true);
static FOLLOW_SYSTEM: AtomicBool = AtomicBool::new(false);
static WINDOW_FOCUSED: AtomicBool = AtomicBool::new(true);
static KEYBOARD_NAV: AtomicBool = AtomicBool::new(false);
/// [base, fill no escuro (Light2), texto no escuro (Light3), fill no claro (Dark1), texto no claro (Dark2)]
static ACCENT: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

#[inline]
pub fn is_dark() -> bool {
    DARK_MODE.load(Relaxed)
}

/// `true` quando a última interação foi pelo teclado. Só então o anel de foco aparece: no WinUI,
/// foco dado por clique ou por código (o botão padrão de um diálogo) não desenha o anel.
#[inline]
pub fn focus_visible() -> bool {
    KEYBOARD_NAV.load(Relaxed)
}

/// Paleta neutra do tema atual.
#[inline]
pub fn pal() -> &'static Palette {
    if is_dark() { &DARK } else { &LIGHT }
}

/// Cores de destaque já resolvidas para o tema atual.
#[derive(Debug, Clone, Copy)]
pub struct Accent {
    /// SystemAccentColor (fundo de texto selecionado).
    pub base: Color32,
    /// AccentFillColorDefault: botão accent, toggle ligado, checkbox marcado, indicador de seleção.
    pub fill: Color32,
    /// AccentFillColorSecondary (hover, 90%).
    pub fill_hover: Color32,
    /// AccentFillColorTertiary (pressed, 80%).
    pub fill_pressed: Color32,
    /// AccentTextFillColorPrimary: links e texto de destaque.
    pub text: Color32,
    /// TextOnAccentFillColorPrimary: texto/ícone sobre `fill`.
    pub on_accent: Color32,
    /// TextOnAccentFillColorSecondary: o mesmo, com o controle pressionado.
    pub on_accent_secondary: Color32,
}

fn pack(c: Color32) -> u32 {
    u32::from_le_bytes(c.to_array())
}

fn unpack(v: u32) -> Color32 {
    let [r, g, b, a] = v.to_le_bytes();
    Color32::from_rgba_premultiplied(r, g, b, a)
}

/// Preto ou branco, o que contrastar mais com `bg` (limiar escolhido pelo kit).
pub fn on_color(bg: Color32) -> Color32 {
    let l = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if l > 140.0 { Color32::BLACK } else { Color32::WHITE }
}

#[inline]
pub fn accent() -> Accent {
    let (fill_i, text_i) = if is_dark() { (1, 2) } else { (3, 4) };
    let fill = unpack(ACCENT[fill_i].load(Relaxed));
    let on_accent = on_color(fill);
    Accent {
        base: unpack(ACCENT[0].load(Relaxed)),
        fill,
        fill_hover: fill.gamma_multiply(0.9),
        fill_pressed: fill.gamma_multiply(0.8),
        text: unpack(ACCENT[text_i].load(Relaxed)),
        on_accent,
        // #80000000 sobre o accent claro do tema escuro, #B3FFFFFF sobre o escuro do tema claro.
        on_accent_secondary: on_accent.gamma_multiply(if on_accent == Color32::BLACK { 0.5 } else { 0.7 }),
    }
}

/// Tons da cor de destaque. No Windows eles vêm do sistema, não do WinUI: para o azul padrão
/// usamos os tons que o Windows 11 mostra; para outras cores, uma aproximação em HSV
/// (mesma proporção de saturação e brilho que os tons do azul têm em relação à base).
fn shades(base: Color32) -> [Color32; 5] {
    if base == ACCENT_BLUE {
        let rgb = |v: u32| argb(0xFF00_0000 | v);
        return [base, rgb(0x4CC2FF), rgb(0x99EBFF), rgb(0x0067C0), rgb(0x003E92)];
    }
    // HSV sobre os valores sRGB (o `Hsva` do egui trabalha em espaço linear e desbotaria a cor).
    let [r, g, b] = [base.r(), base.g(), base.b()].map(|c| c as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    let mk = |s: f32, v: f32| {
        let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let f = |n: f32| {
            let k = (n + h) % 6.0;
            ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
        };
        Color32::from_rgb(f(5.0), f(3.0), f(1.0))
    };
    [base, mk(s * 0.70, max + 0.20), mk(s * 0.40, 1.0), mk(s, max * 0.90), mk(s, max * 0.69)]
}

/// Chame uma vez em `App::new`. `icon_font` são os bytes de uma fonte de ícones
/// (ex.: `include_bytes!("../assets/fonts/Phosphor.ttf")`).
/// A variável de ambiente `FLUENT_THEME=light|dark` força o tema inicial: serve para testar e
/// capturar telas nos dois temas sem mexer no código.
pub fn install(ctx: &egui::Context, mode: ThemeMode, accent_base: Color32, icon_font: Option<&'static [u8]>) {
    install_fonts(ctx, icon_font);
    let mode = match std::env::var("FLUENT_THEME").as_deref() {
        Ok("light") => ThemeMode::Light,
        Ok("dark") => ThemeMode::Dark,
        _ => mode,
    };
    set_theme(ctx, mode, accent_base);
}

/// Troca tema e cor de destaque em tempo de execução (ex.: página de configurações).
/// Chame só quando a escolha mudar, nunca todo frame: recria os dois `Style`.
pub fn set_theme(ctx: &egui::Context, mode: ThemeMode, accent_base: Color32) {
    let s = shades(accent_base);
    for (slot, c) in ACCENT.iter().zip(s) {
        slot.store(pack(c), Relaxed);
    }
    ctx.set_style_of(Theme::Dark, build_style(ctx, Theme::Dark, &DARK, s[0], s[2]));
    ctx.set_style_of(Theme::Light, build_style(ctx, Theme::Light, &LIGHT, s[0], s[4]));
    ctx.set_theme(match mode {
        ThemeMode::System => ThemePreference::System,
        ThemeMode::Light => ThemePreference::Light,
        ThemeMode::Dark => ThemePreference::Dark,
    });
    FOLLOW_SYSTEM.store(mode == ThemeMode::System, Relaxed);
    if mode == ThemeMode::System {
        query_system_theme(ctx);
    }
    sync(ctx);
}

/// Uma vez por frame, antes de qualquer controle; `begin(ui)` já chama. Mantém `pal()`/`accent()`
/// em dia com o tema em uso e anota se a navegação é por teclado (`focus_visible`).
pub fn sync(ctx: &egui::Context) {
    DARK_MODE.store(ctx.theme() == Theme::Dark, Relaxed);
    let (pointer, key, focused) = ctx.input(|i| {
        let key = i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }));
        (i.pointer.any_pressed(), key, i.focused)
    });
    if pointer || key {
        KEYBOARD_NAV.store(key && !pointer, Relaxed);
    }
    // Ao voltar para a janela, confere se o tema do sistema mudou enquanto ela estava atrás.
    if focused && !WINDOW_FOCUSED.swap(focused, Relaxed) && FOLLOW_SYSTEM.load(Relaxed) {
        query_system_theme(ctx);
    }
    WINDOW_FOCUSED.store(focused, Relaxed);
}

/// Lê uma configuração de aparência do portal XDG (GNOME, KDE Plasma e a maioria dos desktops).
/// `None` se não houver `gdbus`, portal ou a chave pedida.
fn portal_read(key: &str) -> Option<String> {
    if !cfg!(target_os = "linux") { return None; }
    let out = std::process::Command::new("gdbus")
        .args(["call", "--session", "--timeout", "2", "--dest", "org.freedesktop.portal.Desktop"])
        .args(["--object-path", "/org/freedesktop/portal/desktop"])
        .args(["--method", "org.freedesktop.portal.Settings.Read", "org.freedesktop.appearance", key])
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// No Linux o winit não informa se o sistema está em tema claro ou escuro, e sem isso
/// `ThemeMode::System` seria sempre escuro. Aqui a pergunta vai ao portal XDG numa thread
/// (não trava a interface); a resposta ajusta o `fallback_theme` do egui.
fn query_system_theme(ctx: &egui::Context) {
    if !cfg!(target_os = "linux") { return; }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // Resposta: `(<<uint32 1>>,)`. 1 = prefere escuro; 2 e 0 (sem preferência) = claro.
        let Some(out) = portal_read("color-scheme") else { return };
        let Some(value) = out.split("uint32 ").nth(1).and_then(|s| s.chars().next()) else { return };
        let theme = if value == '1' { Theme::Dark } else { Theme::Light };
        if ctx.options(|o| o.fallback_theme) != theme {
            ctx.options_mut(|o| o.fallback_theme = theme);
            ctx.request_repaint();
        }
    });
}

/// Cor de destaque escolhida pelo usuário no sistema (portal XDG: GNOME 47+, KDE Plasma 6).
/// Leva alguns milissegundos: chame uma vez, em `App::new`:
/// `install(ctx, ThemeMode::System, system_accent().unwrap_or(ACCENT_BLUE), icones)`.
pub fn system_accent() -> Option<Color32> {
    // Resposta: `(<<(0.21, 0.52, 0.89)>>,)`, componentes sRGB de 0 a 1; fora disso = sem cor definida.
    let out = portal_read("accent-color")?;
    let inner = out.split("<<(").nth(1)?.split(')').next()?;
    let mut parts = inner.split(',').map(|v| v.trim().parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)));
    let mut next = || parts.next().flatten().map(|v| (v * 255.0).round() as u8);
    Some(Color32::from_rgb(next()?, next()?, next()?))
}

fn build_style(ctx: &egui::Context, theme: Theme, p: &Palette, base: Color32, accent_text: Color32) -> egui::Style {
    let mut style = (*ctx.style_of(theme)).clone();
    style.text_styles = [
        (TextStyle::Small, FontId::new(CAPTION, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(BODY, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(BODY, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        (TextStyle::Heading, FontId::new(SUBTITLE, semibold())),
    ]
    .into();
    style.animation_time = ANIM_FAST;
    style.interaction.selectable_labels = false; // texto de UI não é selecionável no WinUI
    style.interaction.tooltip_delay = 0.5;

    let s = &mut style.spacing;
    s.item_spacing = Vec2::splat(SP_S);
    s.button_padding = Vec2::new(11.0, 5.0); // ButtonPadding 11,5,11,6
    s.interact_size = Vec2::new(40.0, CONTROL_H);
    s.window_margin = Margin::same(16); // FlyoutContentPadding
    s.menu_margin = Margin::same(4);
    s.indent = 28.0;
    s.icon_width = 20.0; // CheckBoxSize
    s.icon_width_inner = 12.0;
    s.icon_spacing = SP_S;
    s.slider_rail_height = 4.0;
    s.tooltip_width = 320.0; // ToolTipMaxWidth
    s.scroll.floating = true; // barra fina que engrossa no hover, como no Windows 11
    s.scroll.bar_width = 6.0;
    s.scroll.floating_width = 2.0;
    s.scroll.floating_allocated_width = 0.0;
    s.scroll.handle_min_length = 30.0;
    s.scroll.active_handle_opacity = 0.5; // cinza médio (ControlStrongFill), não a cor do texto
    s.scroll.interact_handle_opacity = 0.5;

    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg_base;
    v.window_fill = p.bg_flyout;
    v.window_stroke = Stroke::new(1.0, p.stroke_flyout);
    v.window_corner_radius = CornerRadius::same(RADIUS_OVERLAY);
    v.menu_corner_radius = CornerRadius::same(RADIUS_OVERLAY);
    v.window_highlight_topmost = false;
    // Sombras: aproximação do kit para as elevações 128 (diálogo) e 32 (flyout) do Windows 11.
    v.window_shadow = Shadow { offset: [0, 32], blur: 64, spread: 0, color: Color32::from_black_alpha(if p.dark { 96 } else { 48 }) };
    v.popup_shadow = Shadow { offset: [0, 8], blur: 16, spread: 0, color: Color32::from_black_alpha(if p.dark { 66 } else { 36 }) };
    v.extreme_bg_color = p.bg_secondary;
    v.text_edit_bg_color = Some(p.control);
    v.faint_bg_color = p.card_secondary;
    v.code_bg_color = p.control;
    v.weak_text_color = Some(p.text_secondary);
    v.hyperlink_color = accent_text;
    v.warn_fg_color = p.caution;
    v.error_fg_color = p.critical;
    v.text_cursor.stroke = Stroke::new(1.0, p.text);
    v.selection.bg_fill = base; // TextControlSelectionHighlightColor = SystemAccentColor
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.slider_trailing_fill = true;
    v.striped = false;
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v.disabled_alpha = 0.4; // ~TextFillColorDisabled

    let r = CornerRadius::same(RADIUS_CONTROL);
    let border = Stroke::new(1.0, p.stroke_control);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.stroke_divider);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;
    for (wv, fill, fg) in [
        (&mut w.inactive, p.control, p.text),
        (&mut w.hovered, p.control_secondary, p.text),
        (&mut w.active, p.control_tertiary, p.text_secondary),
        (&mut w.open, p.control_tertiary, p.text),
    ] {
        wv.weak_bg_fill = fill; // fundo de botões e combos nativos do egui
        wv.bg_fill = p.control_alt_quarternary;
        wv.bg_stroke = border;
        wv.fg_stroke = Stroke::new(1.0, fg);
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }
    style.visuals = v;
    style
}

// ── Tipografia ──
static SEMIBOLD: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name("semibold".into()));
static ICONS: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name("icons".into()));

/// Família semibold (peso 600) usada em títulos e BodyStrong.
pub fn semibold() -> FontFamily {
    SEMIBOLD.clone()
}

/// Fonte para glifos de ícone. A fonte de ícones vem primeiro nesta família porque fontes de
/// texto como a Inter também ocupam a área de uso privado (U+E000..) e ganhariam a disputa.
pub fn icon_font(size: f32) -> FontId {
    FontId::new(size, ICONS.clone())
}

/// Ícone avulso como texto: `ui.label(icon_text(icon::GEAR, 16.0))`.
pub fn icon_text(icon: &str, size: f32) -> RichText {
    RichText::new(icon).font(icon_font(size))
}

fn ramp(text: impl Into<String>, size: f32, line: f32, strong: bool) -> RichText {
    let t = RichText::new(text).size(size).line_height(Some(line));
    if strong { t.family(semibold()) } else { t }
}

/// Título de página: 28/36 semibold.
pub fn title(text: impl Into<String>) -> RichText {
    ramp(text, TITLE, 36.0, true)
}
/// Título de seção: 20/28 semibold.
pub fn subtitle(text: impl Into<String>) -> RichText {
    ramp(text, SUBTITLE, 28.0, true)
}
/// Ênfase: 14/20 semibold (cabeçalho de grupo, título de card e de InfoBar).
pub fn body_strong(text: impl Into<String>) -> RichText {
    ramp(text, BODY, 20.0, true)
}
/// Texto corrido: 14/20.
pub fn body(text: impl Into<String>) -> RichText {
    ramp(text, BODY, 20.0, false)
}
/// Legenda/descrição: 12/16 na cor secundária.
pub fn caption(text: impl Into<String>) -> RichText {
    ramp(text, CAPTION, 16.0, false).color(pal().text_secondary)
}

// ── Fontes ──
/// Fontes de UI em ordem de preferência: (arquivo regular, semibold/bold da mesma família).
/// Lista vazia = fonte variável: o peso 600 sai do eixo `wght` do próprio arquivo.
const UI_FONTS: &[(&str, &[&str])] = &[
    #[cfg(target_os = "macos")]
    ("SFNS.ttf", &[]),
    ("SegUIVar.ttf", &[]),
    ("segoeui.ttf", &["seguisb.ttf", "segoeuib.ttf"]),
    ("Selawik-Regular.ttf", &["Selawik-Semibold.ttf", "Selawik-Bold.ttf"]),
    ("selawk.ttf", &["selawksb.ttf", "selawkb.ttf"]),
    ("InterVariable.ttf", &[]),
    ("Inter-Regular.ttf", &["Inter-SemiBold.ttf", "Inter-Bold.ttf"]),
    ("Inter-Regular.otf", &["Inter-SemiBold.otf", "Inter-Bold.otf"]),
    ("AdwaitaSans-Regular.ttf", &[]),
    ("NotoSans[wght].ttf", &[]),
    ("NotoSans-Regular.ttf", &["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"]),
    ("OpenSans-Regular.ttf", &["OpenSans-SemiBold.ttf", "OpenSans-Bold.ttf"]),
    ("Cantarell-VF.otf", &[]),
    ("DejaVuSans.ttf", &["DejaVuSans-Bold.ttf"]),
];
const MONO_FONTS: &[&str] = &[
    #[cfg(target_os = "macos")]
    "SFNSMono.ttf",
    "CascadiaMono.ttf", "CascadiaCode.ttf", "JetBrainsMono-Regular.ttf", "NotoSansMono-Regular.ttf",
    "DejaVuSansMono.ttf",
];

/// Uma única varredura das pastas de fontes do usuário e do sistema (até 3 níveis),
/// guardando só os arquivos das listas acima: nome em minúsculas -> caminho.
fn find_fonts() -> HashMap<String, PathBuf> {
    fn walk(dir: &Path, depth: u8, wanted: &[&str], found: &mut HashMap<String, PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for ent in rd.flatten() {
            let path = ent.path();
            if ent.file_type().is_ok_and(|t| t.is_dir()) {
                if depth > 0 {
                    walk(&path, depth - 1, wanted, found);
                }
                continue;
            }
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or_default();
            if wanted.iter().any(|w| w.eq_ignore_ascii_case(name)) {
                found.entry(name.to_ascii_lowercase()).or_insert(path);
            }
        }
    }
    let wanted: Vec<&str> =
        UI_FONTS.iter().flat_map(|(r, s)| [*r].into_iter().chain(s.iter().copied())).chain(MONO_FONTS.iter().copied()).collect();
    let var = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        // Fontes do usuário e do sistema (é onde mora a Segoe UI).
        dirs.extend(var("LOCALAPPDATA").map(|d| d.join(r"Microsoft\Windows\Fonts")));
        dirs.push(var("WINDIR").unwrap_or_else(|| r"C:\Windows".into()).join("Fonts"));
    } else if cfg!(target_os = "macos") {
        dirs.extend(var("HOME").map(|d| d.join("Library/Fonts")));
        dirs.push("/System/Library/Fonts".into());
        dirs.push("/Library/Fonts".into());
    } else {
        if let Some(home) = var("HOME") {
            dirs.push(home.join(".local/share/fonts"));
            dirs.push(home.join(".fonts"));
        }
        dirs.push("/usr/share/fonts".into());
        dirs.push("/usr/local/share/fonts".into());
    }
    let mut found = HashMap::new();
    for d in &dirs {
        walk(d, 3, &wanted, &mut found);
    }
    found
}

/// Instala a fonte de UI (Segoe UI → Selawik → Inter → Adwaita Sans → Noto Sans...),
/// a família `semibold()` e a família de ícones. Sem nenhuma delas, sobram as fontes do egui.
pub fn install_fonts(ctx: &egui::Context, icon_font: Option<&'static [u8]>) {
    let mut defs = FontDefinitions::default();
    let found = find_fonts();
    let read = |name: &str| found.get(&name.to_ascii_lowercase()).and_then(|p| std::fs::read(p).ok());
    let (regular, semi) = UI_FONTS
        .iter()
        .find_map(|(reg, strong)| Some((Some(read(reg)?), strong.iter().find_map(|s| read(s)))))
        .unwrap_or((None, None));
    let mono = MONO_FONTS.iter().find_map(|m| read(m));
    let base_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let base_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let (mut prop, mut strong, mut monos) = (Vec::new(), Vec::new(), Vec::new());

    if let Some(bytes) = semi {
        defs.font_data.insert("ui-semibold".into(), FontData::from_owned(bytes).into());
        strong.push("ui-semibold".to_owned());
    } else if let Some(bytes) = &regular {
        // Fonte variável: o mesmo arquivo com o eixo de peso em 600. Em fonte estática não muda nada.
        let tweak = FontTweak { coords: VariationCoords::new([("wght", 600.0)]), ..Default::default() };
        defs.font_data.insert("ui-semibold".into(), FontData::from_owned(bytes.clone()).tweak(tweak).into());
        strong.push("ui-semibold".to_owned());
    }
    if let Some(bytes) = regular {
        defs.font_data.insert("ui-regular".into(), FontData::from_owned(bytes).into());
        prop.push("ui-regular".to_owned());
    }
    if let Some(bytes) = mono {
        defs.font_data.insert("ui-mono".into(), FontData::from_owned(bytes).into());
        monos.push("ui-mono".to_owned());
    }
    prop.extend(base_prop.iter().cloned());
    strong.extend(prop.iter().cloned());
    monos.extend(base_mono);
    let mut icons = prop.clone();
    if let Some(bytes) = icon_font {
        defs.font_data.insert("icons".into(), FontData::from_static(bytes).into());
        icons.insert(0, "icons".to_owned());
        for fam in [&mut prop, &mut strong, &mut monos] {
            fam.push("icons".to_owned());
        }
    }
    defs.families.insert(ICONS.clone(), icons);
    defs.families.insert(FontFamily::Proportional, prop);
    defs.families.insert(semibold(), strong);
    defs.families.insert(FontFamily::Monospace, monos);
    ctx.set_fonts(defs);
}
