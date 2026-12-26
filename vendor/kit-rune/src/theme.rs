//! Cores, tipografia e medidas do visual web, nos temas claro e escuro.
//!
//! Nas telas, use os papéis de `k.c` (`text_muted`, `bg_base`, `border_base`, `success`...) e nunca
//! um número de cor. É isso que faz o mesmo código servir aos dois temas.

use rune::{Color, HelpLook, Shadow, TextStyle};
use rune_kit::{
    BadgeMetrics, Button, ButtonMetrics, ButtonSkin, BySize, CalloutMetrics, CheckboxColors,
    DialogMetrics, FieldMetrics, IconButtonMetrics, Kit, Palette, PaletteFocus, PaletteSeed,
    PopupRowMetrics, ProgressMetrics, ScrollBarStyle, SegmentedLook, SegmentedMetrics, StateColors,
    SwitchMetrics, TableStyle, TextAreaMetrics,
};

/// As cores de um tema, em `0xRRGGBB`. Cada estado é o par `(texto, fundo)`.
struct Tones {
    canvas: u32,
    side: u32,
    panel: u32,
    raised: u32,
    track: u32,
    line: u32,
    grid: u32,
    outline: u32,
    ink: u32,
    ink2: u32,
    ink3: u32,
    accent: u32,
    /// O botão principal, que leva texto branco.
    button: u32,
    /// O botão que apaga ou encerra.
    danger: u32,
    series: [u32; 3],
    ok: (u32, u32),
    warn: (u32, u32),
    bad: (u32, u32),
    info: (u32, u32),
}

const DARK: Tones = Tones {
    canvas: 0x15181E,
    side: 0x12151A,
    panel: 0x1C2028,
    raised: 0x252A34,
    track: 0x3A4352,
    line: 0x313846,
    grid: 0x2A303C,
    outline: 0x6B778C,
    ink: 0xECEFF4,
    ink2: 0xA3ADBD,
    ink3: 0x8791A2,
    accent: 0x5B8CFF,
    button: 0x3F6CE2,
    danger: 0xC93F48,
    series: [0x5B8CFF, 0x14A085, 0xCC6F2A],
    ok: (0x4CC38A, 0x1B3A2E),
    warn: (0xF2B25C, 0x3D3020),
    bad: (0xF2777A, 0x40252A),
    info: (0x8FB0FF, 0x1F2D4D),
};

const LIGHT: Tones = Tones {
    canvas: 0xF3F5F8,
    side: 0xFBFCFD,
    panel: 0xFFFFFF,
    raised: 0xEBEEF4,
    track: 0xC3CAD6,
    line: 0xDDE2EA,
    grid: 0xE8ECF2,
    outline: 0x7F8A9E,
    ink: 0x1A2130,
    ink2: 0x535E70,
    ink3: 0x606A7E,
    accent: 0x2F5FE8,
    button: 0x3A69EE,
    danger: 0xC2333F,
    series: [0x2F5FE8, 0x12907C, 0xC26F0E],
    ok: (0x17734A, 0xE0F3E8),
    warn: (0x8A5200, 0xFBEED6),
    bad: (0xB4303C, 0xFBE4E6),
    info: (0x2450CC, 0xE5ECFD),
};

fn tones(dark: bool) -> &'static Tones {
    if dark { &DARK } else { &LIGHT }
}

const fn font(size: f32, weight: f32, line: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(line)
}

/// Título da página.
pub const TITLE: TextStyle = font(24.0, 600.0, 32.0);
/// Título de card.
pub const HEADING: TextStyle = font(14.0, 600.0, 20.0);
/// Número em destaque de um indicador.
pub const NUMBER: TextStyle = font(26.0, 600.0, 32.0);
/// Rótulo de eixo e de etiqueta.
pub const TINY: TextStyle = font(12.0, 400.0, 16.0);

/// Raio dos cards; os controles usam 8.
pub const CARD_RADIUS: f32 = 12.0;

fn shadow(y: f32, blur: f32, color: Color) -> Shadow {
    Shadow {
        y,
        blur,
        color,
        ..Shadow::default()
    }
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.luminance() + 0.05, b.luminance() + 0.05);
    a.max(b) / a.min(b)
}

/// Leva `color` na direção de `to`, de 1% em 1%, até ter o contraste `min` com cada cor de `others`.
fn readable(color: Color, to: Color, min: f32, others: &[Color]) -> Color {
    (0..=100)
        .map(|i| color.mix(to, i as f32 / 100.0))
        .find(|c| others.iter().all(|o| contrast(*c, *o) >= min))
        .unwrap_or(to)
}

/// O lado para onde uma cor ganha contraste com o fundo do tema.
fn away(dark: bool) -> Color {
    if dark { Color::WHITE } else { Color::BLACK }
}

/// O fundo cheio da cor de destaque: aparece sobre o card e leva branco por cima.
pub(crate) fn accent_fill(dark: bool, accent: Option<u32>) -> Color {
    let t = tones(dark);
    let Some(accent) = accent else {
        return Color::srgb(t.button);
    };
    let panel = Color::srgb(t.panel);
    let visible = readable(Color::srgb(accent), away(dark), 3.0, &[panel]);
    readable(visible, Color::BLACK, 4.5, &[Color::WHITE])
}

/// O tema completo: componentes do rune-kit com as cores, a letra e as medidas deste kit.
///
/// `accent` é a cor de destaque em `0xRRGGBB`; `None` é o azul do kit. Qualquer cor serve, porque
/// ela clareia ou escurece até o texto ficar legível.
pub fn kit(dark: bool, accent: Option<u32>) -> Kit {
    let t = tones(dark);
    let c = Color::srgb;
    let fill = accent_fill(dark, accent);
    let surfaces = [t.canvas, t.side, t.panel, t.raised].map(c);
    let ink = readable(c(accent.unwrap_or(t.accent)), away(dark), 4.5, &surfaces);
    let state = |(ink, fill): (u32, u32)| StateColors {
        bg: c(fill),
        fg: c(ink),
        border: c(ink).alpha(0.3),
        icon: c(ink),
    };
    let seed = PaletteSeed {
        bg: c(t.panel),
        fg: c(t.ink),
        accent: ink,
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Accent);
    k.c = Palette {
        page: c(t.canvas),
        bg_deep: c(t.side),
        layer_01: c(t.panel),
        layer_02: c(t.raised),
        layer_03: c(t.raised),
        layer_04: c(t.track),
        surface_base: c(t.raised),
        surface_raised: c(t.panel),
        surface_raised_base: c(t.panel),
        bg_button_neutral: c(if dark { t.raised } else { t.panel }),
        // Preenchimento de chave ligada, caixa marcada e trilho: leva branco por cima.
        bg_accent: fill,
        // O dia escolhido no calendário.
        bg_contrast: fill,
        text_contrast: Color::WHITE,
        icon_contrast: Color::WHITE,
        text_muted: c(t.ink2),
        text_faint: c(t.ink3),
        text_weak: c(t.ink2),
        icon_muted: c(t.ink2),
        icon_faint: c(t.ink3),
        std_icon: c(t.ink2),
        border_base: c(t.line),
        border_muted: c(t.grid),
        border_strong: c(t.outline),
        border_weak: c(t.outline),
        border_hover: c(t.ink2),
        std_border: c(t.line),
        knob: Color::WHITE,
        knob_on: Color::WHITE,
        scrim: Color::BLACK.alpha(if dark { 0.5 } else { 0.32 }),
        success: state(t.ok),
        warning: state(t.warn),
        danger: state(t.bad),
        info: state(t.info),
        ..k.c
    };

    let (regular, medium) = (font(14.0, 400.0, 20.0), font(14.0, 500.0, 20.0));
    let (small, small_medium) = (font(13.0, 400.0, 18.0), font(13.0, 500.0, 18.0));
    k.ty.ui = regular;
    k.ty.ui_compact = regular;
    k.ty.body = regular;
    k.ty.text_small = regular;
    k.ty.ui_medium = medium;
    k.ty.body_medium = medium;
    k.ty.text_small_medium = medium;
    k.ty.small = small;
    k.ty.text_xsmall = small;
    k.ty.small_medium = small_medium;
    k.ty.text_xsmall_medium = small_medium;

    let shade = |a: f32| Color::BLACK.alpha(if dark { a } else { a * 0.35 });
    let edge = Shadow {
        spread: 1.0,
        color: c(t.line),
        ..Shadow::default()
    };
    k.elevation.button_neutral = vec![shadow(1.0, 2.0, shade(0.25)), edge];
    k.elevation.elements = vec![shadow(1.0, 2.0, shade(0.3))];
    k.elevation.floating = vec![shadow(8.0, 24.0, shade(0.45)), edge];
    k.elevation.overlay = vec![shadow(16.0, 48.0, shade(0.5))];

    k.segments_fit_labels = true;
    let button = |height, padding_x, icon| ButtonMetrics {
        height,
        padding_x,
        radius: 8.0,
        icon,
    };
    let square = |size, icon| IconButtonMetrics {
        size,
        radius: 8.0,
        icon,
    };
    k.metrics.button = Some(BySize {
        small: button(28.0, 10.0, 16.0),
        regular: button(36.0, 14.0, 18.0),
        ..ButtonMetrics::kit(&k)
    });
    k.metrics.icon_button = Some(BySize {
        small: square(28.0, 16.0),
        regular: square(36.0, 18.0),
        ..IconButtonMetrics::kit(&k)
    });
    k.metrics.field = Some(FieldMetrics {
        height: 36.0,
        padding_x: 12.0,
        radius: 8.0,
        ..FieldMetrics::kit(&k)
    });
    k.metrics.text_area = Some(TextAreaMetrics {
        style: regular,
        padding: 12.0,
    });
    k.metrics.checkbox = Some(CheckboxColors {
        fill: k.c.bg_accent,
        border: k.c.bg_accent,
        mark: Color::WHITE,
        size: 18.0,
        radius: 5.0,
        ..CheckboxColors::kit(&k)
    });
    // Botão redondo como na web, com a altura mínima de um alvo de clique (24 px).
    let round = SwitchMetrics {
        track_width: 40.0,
        track_height: 24.0,
        knob_width: 18.0,
        knob_height: 18.0,
        inset: 3.0,
    };
    k.metrics.switch = Some(BySize {
        mini: round,
        ..SwitchMetrics::NS_SWITCH
    });
    k.metrics.segmented = Some(SegmentedMetrics {
        height: 36.0,
        padding_x: 12.0,
        radius: 9.0,
        inset: 4.0,
        gap: 0.0,
    });
    k.metrics.segmented_look = Some(SegmentedLook {
        track_fill: c(if dark { t.panel } else { t.raised }),
        track_border_width: 1.0,
        track_border_color: c(t.line),
        indicator_fill: c(if dark { t.raised } else { t.panel }),
        indicator_border_width: 0.0,
        indicator_elevated: true,
        flat: true,
        ..SegmentedLook::kit(&k)
    });
    k.metrics.progress = Some(ProgressMetrics {
        height: 6.0,
        border_width: 0.0,
        track_radius: 3.0,
        fill_radius: 3.0,
    });
    k.metrics.badge = Some(BadgeMetrics {
        height: 22.0,
        padding_x: 9.0,
        radius: 11.0,
        border_width: 1.0,
    });
    k.metrics.callout = Some(CalloutMetrics {
        padding_x: 14.0,
        padding_y: 12.0,
        gap: 10.0,
        radius: 10.0,
        ..CalloutMetrics::kit(&k)
    });
    k.metrics.dialog = Some(DialogMetrics {
        radius: CARD_RADIUS,
        padding: 20.0,
        title: Some(font(16.0, 600.0, 24.0)),
        border_width: 1.0,
        border_color: Some(c(t.line)),
        ..DialogMetrics::kit(&k)
    });
    k.metrics.popup_row = Some(PopupRowMetrics {
        height: 32.0,
        radius: 6.0,
        ..PopupRowMetrics::kit(&k)
    });
    k
}

/// As cores de um gráfico com várias séries, sempre nesta ordem: a primeira série é a primeira cor.
/// Não mudam com a cor de destaque, que poderia se confundir com uma delas.
pub fn series(k: &Kit) -> [Color; 3] {
    tones(k.dark).series.map(Color::srgb)
}

/// O botão da ação principal. Use um por página ou diálogo; os demais são `Button::new`.
pub fn primary(k: &Kit, label: impl Into<String>) -> Button {
    Button::new(label).skin(primary_skin(k))
}

/// O botão de uma ação que apaga ou encerra algo, para o rodapé do diálogo de confirmação.
pub fn destructive(k: &Kit, label: impl Into<String>) -> Button {
    Button::new(label).skin(solid(Color::srgb(tones(k.dark).danger)))
}

fn primary_skin(k: &Kit) -> ButtonSkin {
    let top = k.c.bg_accent;
    let bottom = top.mix(Color::BLACK, 0.12);
    let mut skin = solid(bottom);
    skin.sheen = Some([top, bottom]);
    skin.shadows.push(shadow(4.0, 12.0, bottom.alpha(0.25)));
    skin
}

/// Um botão cheio, com o texto branco nos dois temas.
fn solid(fill: Color) -> ButtonSkin {
    ButtonSkin {
        fill,
        sheen: None,
        shadows: vec![shadow(1.0, 2.0, Color::BLACK.alpha(0.2))],
        ring: None,
        hover: Color::WHITE.alpha(0.08),
        pressed: Color::BLACK.alpha(0.12),
        ink: Color::WHITE,
        icon: Color::WHITE,
        icon_hover: None,
        icon_pressed: None,
        disabled_opacity: 0.45,
    }
}

/// Linhas de 36 px, sem listras, na letra do kit. Para mudar uma medida só, use
/// `TableStyle { row_height: 48.0, ..table_style(k) }`.
pub fn table_style(k: &Kit) -> TableStyle {
    let c = &k.c;
    // Cor cheia: a coluna fixa pinta a linha por cima dela mesma, e uma cor translúcida somaria.
    let tint = c.bg_base.mix(c.text_accent, 0.24);
    let inks = [
        c.text_base,
        c.text_muted,
        c.success.fg,
        c.warning.fg,
        c.danger.fg,
    ];
    TableStyle {
        row_height: 36.0,
        header_height: 38.0,
        cell_pad: 16.0,
        font: k.ty.ui,
        header_font: k.ty.small_medium,
        rule: c.border_muted,
        selected: readable(tint, c.bg_base, 4.5, &inks),
        stripe: Color::TRANSPARENT,
        ..TableStyle::from_kit(k)
    }
}

/// Barra fina, sempre à vista enquanto há o que rolar, como na web e no KDE.
pub fn scroll_bar(k: &Kit) -> ScrollBarStyle {
    ScrollBarStyle::from_kit(k)
        .thumb(k.c.border_strong.alpha(0.5))
        .always_visible()
}

/// A dica que aparece ao parar o mouse sobre algo com `.help("...")`.
pub(crate) fn tooltip(k: &Kit) -> HelpLook {
    let t = tones(k.dark);
    let mut look = HelpLook::system(k.dark);
    look.fill = Color::srgb(if k.dark { t.raised } else { t.ink });
    look.ink = if k.dark { k.c.text_base } else { Color::WHITE };
    look.ring = k.dark.then_some((1.0, Color::srgb(t.track)));
    look.radius = 6.0;
    look.padding = [10.0, 6.0];
    look.font = k.ty.small;
    look
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O azul do kit e 216 cores de destaque, do preto ao branco.
    fn accents() -> impl Iterator<Item = Option<u32>> {
        let step = |i: u32| i % 6 * 0x33;
        let colors = (0..216).map(move |i| step(i / 36) << 16 | step(i / 6) << 8 | step(i));
        std::iter::once(None).chain(colors.map(Some))
    }

    /// WCAG AA: texto com 4,5:1 e contorno de controle com 3:1, nos dois temas e com qualquer cor
    /// de destaque.
    #[test]
    fn contrast_passes_in_both_themes_with_any_accent() {
        for (dark, accent) in [false, true]
            .into_iter()
            .flat_map(|dark| accents().map(move |accent| (dark, accent)))
        {
            let k = kit(dark, accent);
            let c = &k.c;
            let mut pairs = vec![
                (c.text_contrast, c.bg_accent, 4.5),
                (c.text_contrast, c.bg_contrast, 4.5),
            ];
            for skin in [primary_skin(&k), solid(Color::srgb(tones(dark).danger))] {
                let top = skin.sheen.map_or(skin.fill, |sheen| sheen[0]);
                pairs.extend([(skin.ink, skin.fill, 4.5), (skin.ink, top, 4.5)]);
            }
            for surface in [c.page, c.bg_deep, c.bg_base, c.layer_02] {
                pairs.extend(
                    [c.text_base, c.text_muted, c.text_faint, c.text_accent]
                        .map(|ink| (ink, surface, 4.5)),
                );
            }
            for s in [c.success, c.warning, c.danger, c.info] {
                pairs.extend([(s.fg, s.bg, 4.5), (s.fg, c.bg_base, 4.5)]);
            }
            let selected = table_style(&k).selected;
            pairs.extend(
                [c.text_base, c.text_muted, c.success.fg, c.danger.fg]
                    .map(|ink| (ink, selected, 4.5)),
            );
            assert_ne!(selected, c.bg_base, "a linha escolhida precisa aparecer");
            pairs.extend([
                (c.border_strong, c.bg_base, 3.0),
                (c.bg_accent, c.bg_base, 3.0),
            ]);
            pairs.extend(series(&k).map(|ink| (ink, c.bg_base, 3.0)));
            for (ink, fill, min) in pairs {
                let got = contrast(ink, fill);
                assert!(
                    got >= min,
                    "tema escuro={dark}, destaque {accent:06X?}: {ink:?} sobre {fill:?} tem \
                     {got:.2}, precisa de {min}"
                );
            }
        }
    }
}
