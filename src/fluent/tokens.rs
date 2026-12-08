//! Tokens do WinUI 3 (Windows 11). Valores copiados de microsoft-ui-xaml:
//! `controls/dev/CommonStyles/Common_themeresources_any.xaml` (cores) e dos
//! `*_themeresources.xaml` de cada controle (medidas). Não invente valores novos aqui.
//!
//! O que NÃO vem do repositório e é aproximação deste kit: os tons da cor de destaque
//! (são do sistema operacional; veja `theme::shades`), as sombras, o fundo de `tag` e o
//! limiar de `on_color`. O acrílico e o Mica do Windows não existem aqui: os fundos são sólidos.

use eframe::egui::Color32;

/// `#AARRGGBB` exatamente como aparece no XAML (alfa não pré-multiplicado).
pub const fn argb(v: u32) -> Color32 {
    Color32::from_rgba_unmultiplied_const((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8)
}

/// Cores neutras de um tema. O nome de cada campo segue o token do WinUI
/// (`control` = ControlFillColorDefault, `stroke_card` = CardStrokeColorDefault...).
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    // Texto
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub text_disabled: Color32,
    pub text_inverse: Color32,
    pub text_on_accent_disabled: Color32,
    // Fundo de controles (botão, combo, text box)
    pub control: Color32,
    pub control_secondary: Color32,
    pub control_tertiary: Color32,
    pub control_disabled: Color32,
    pub control_input_active: Color32,
    // Fundo "alt" (checkbox/radio/toggle desligados)
    pub control_alt: Color32,
    pub control_alt_tertiary: Color32,
    pub control_alt_quarternary: Color32,
    // Preenchimento forte (trilho de slider/progress, borda de checkbox)
    pub control_strong: Color32,
    pub control_strong_disabled: Color32,
    pub control_solid: Color32,
    /// ControlStrongStrokeColorDisabled: contorno de checkbox, radio e toggle desabilitados.
    pub stroke_strong_disabled: Color32,
    // Sutil (itens de lista/navegação, botões sem moldura): hover e pressed
    pub subtle: Color32,
    pub subtle_tertiary: Color32,
    pub accent_disabled: Color32,
    // Contornos
    pub stroke_control: Color32,
    pub stroke_control_secondary: Color32,
    pub stroke_on_accent: Color32,
    pub stroke_on_accent_secondary: Color32,
    pub stroke_card: Color32,
    pub stroke_surface: Color32,
    pub stroke_flyout: Color32,
    pub stroke_divider: Color32,
    pub focus_outer: Color32,
    pub focus_inner: Color32,
    // Superfícies
    pub bg_base: Color32,
    pub bg_secondary: Color32,
    pub bg_flyout: Color32,
    pub layer: Color32,
    pub layer_alt: Color32,
    pub card: Color32,
    pub card_secondary: Color32,
    pub smoke: Color32,
    // Sistema (InfoBar, validação, estados)
    pub success: Color32,
    pub caution: Color32,
    pub critical: Color32,
    pub attention_bg: Color32,
    pub success_bg: Color32,
    pub caution_bg: Color32,
    pub critical_bg: Color32,
}

pub const DARK: Palette = Palette {
    dark: true,
    text: argb(0xFFFFFFFF),
    text_secondary: argb(0xC5FFFFFF),
    text_tertiary: argb(0x87FFFFFF),
    text_disabled: argb(0x5DFFFFFF),
    text_inverse: argb(0xE4000000),
    text_on_accent_disabled: argb(0x87FFFFFF),
    control: argb(0x0FFFFFFF),
    control_secondary: argb(0x15FFFFFF),
    control_tertiary: argb(0x08FFFFFF),
    control_disabled: argb(0x0BFFFFFF),
    control_input_active: argb(0xB31E1E1E),
    control_alt: argb(0x19000000),
    control_alt_tertiary: argb(0x0BFFFFFF),
    control_alt_quarternary: argb(0x12FFFFFF),
    control_strong: argb(0x8BFFFFFF),
    control_strong_disabled: argb(0x3FFFFFFF),
    control_solid: argb(0xFF454545),
    stroke_strong_disabled: argb(0x28FFFFFF),
    subtle: argb(0x0FFFFFFF),
    subtle_tertiary: argb(0x0AFFFFFF),
    accent_disabled: argb(0x28FFFFFF),
    stroke_control: argb(0x12FFFFFF),
    stroke_control_secondary: argb(0x18FFFFFF),
    stroke_on_accent: argb(0x14FFFFFF),
    stroke_on_accent_secondary: argb(0x23000000),
    stroke_card: argb(0x19000000),
    stroke_surface: argb(0x66757575),
    stroke_flyout: argb(0x33000000),
    stroke_divider: argb(0x15FFFFFF),
    focus_outer: argb(0xFFFFFFFF),
    focus_inner: argb(0xB3000000),
    bg_base: argb(0xFF202020),
    bg_secondary: argb(0xFF1C1C1C),
    bg_flyout: argb(0xFF2C2C2C),
    layer: argb(0x4C3A3A3A),
    layer_alt: argb(0x0DFFFFFF),
    card: argb(0x0DFFFFFF),
    card_secondary: argb(0x08FFFFFF),
    smoke: argb(0x4D000000),
    success: argb(0xFF6CCB5F),
    caution: argb(0xFFFCE100),
    critical: argb(0xFFFF99A4),
    attention_bg: argb(0x08FFFFFF),
    success_bg: argb(0xFF393D1B),
    caution_bg: argb(0xFF433519),
    critical_bg: argb(0xFF442726),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    text: argb(0xE4000000),
    text_secondary: argb(0x9E000000),
    text_tertiary: argb(0x72000000),
    text_disabled: argb(0x5C000000),
    text_inverse: argb(0xFFFFFFFF),
    text_on_accent_disabled: argb(0xFFFFFFFF),
    control: argb(0xB3FFFFFF),
    control_secondary: argb(0x80F9F9F9),
    control_tertiary: argb(0x4DF9F9F9),
    control_disabled: argb(0x4DF9F9F9),
    control_input_active: argb(0xFFFFFFFF),
    control_alt: argb(0x06000000),
    control_alt_tertiary: argb(0x0F000000),
    control_alt_quarternary: argb(0x18000000),
    control_strong: argb(0x72000000),
    control_strong_disabled: argb(0x51000000),
    control_solid: argb(0xFFFFFFFF),
    stroke_strong_disabled: argb(0x37000000),
    subtle: argb(0x09000000),
    subtle_tertiary: argb(0x06000000),
    accent_disabled: argb(0x37000000),
    stroke_control: argb(0x0F000000),
    stroke_control_secondary: argb(0x29000000),
    stroke_on_accent: argb(0x14FFFFFF),
    stroke_on_accent_secondary: argb(0x66000000),
    stroke_card: argb(0x0F000000),
    stroke_surface: argb(0x66757575),
    stroke_flyout: argb(0x0F000000),
    stroke_divider: argb(0x0F000000),
    focus_outer: argb(0xE4000000),
    focus_inner: argb(0xB3FFFFFF),
    bg_base: argb(0xFFF3F3F3),
    bg_secondary: argb(0xFFEEEEEE),
    bg_flyout: argb(0xFFF9F9F9),
    layer: argb(0x80FFFFFF),
    layer_alt: argb(0xFFFFFFFF),
    card: argb(0xB3FFFFFF),
    card_secondary: argb(0x80F6F6F6),
    smoke: argb(0x4D000000),
    success: argb(0xFF0F7B0F),
    caution: argb(0xFF9D5D00),
    critical: argb(0xFFC42B1C),
    attention_bg: argb(0x80F6F6F6),
    success_bg: argb(0xFFDFF6DD),
    caution_bg: argb(0xFFFFF4CE),
    critical_bg: argb(0xFFFDE7E9),
};

/// Azul padrão do Windows 11 (`SystemAccentColor`). É um valor do sistema, não do repositório do WinUI.
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x00, 0x78, 0xD4);

// Rampa tipográfica (tamanho / altura de linha em px lógicos).
pub const CAPTION: f32 = 12.0; // 12/16 regular
pub const BODY: f32 = 14.0; // 14/20 regular; BodyStrong = 14/20 semibold
pub const BODY_LARGE: f32 = 18.0; // 18/24
pub const SUBTITLE: f32 = 20.0; // 20/28 semibold
pub const TITLE: f32 = 28.0; // 28/36 semibold
pub const TITLE_LARGE: f32 = 40.0; // 40/52 semibold

// Geometria.
pub const RADIUS_CONTROL: u8 = 4; // ControlCornerRadius: botões, campos, cards, itens
pub const RADIUS_OVERLAY: u8 = 8; // OverlayCornerRadius: flyouts, menus, diálogos, camada de conteúdo
pub const CONTROL_H: f32 = 32.0; // altura de botão, text box, combo, slider
pub const ITEM_H: f32 = 36.0; // item de navegação, item de ComboBox e linha de tabela
pub const LIST_ITEM_H: f32 = 40.0; // ListViewItemMinHeight: passo de `list_item` (36 de realce + 4 de folga)
pub const MENU_ITEM_H: f32 = 32.0; // item de menu (28 de realce + 4 de folga)
pub const ICON: f32 = 16.0; // ícone padrão; 20 em cabeçalho de SettingsCard
pub const BUTTON_PAD_X: f32 = 11.0; // margem lateral de botão com texto (8 quando só tem ícone)

// Espaçamento: sempre múltiplos de 4.
pub const SP_XS: f32 = 4.0;
pub const SP_S: f32 = 8.0; // entre botões; entre controle e cabeçalho
pub const SP_M: f32 = 12.0; // entre controle e rótulo; entre áreas de conteúdo
pub const SP_L: f32 = 16.0; // padding de card; borda da superfície até o texto
pub const SP_XL: f32 = 24.0; // padding de diálogo; margem de página (12 em janela estreita)

// NavigationView e janela.
pub const NAV_OPEN_W: f32 = 320.0; // OpenPaneLength (use 240-320 conforme o app)
pub const NAV_COMPACT_W: f32 = 48.0; // CompactPaneLength
pub const BP_COMPACT: f32 = 641.0; // < 641: Minimal (só o botão de menu)
pub const BP_EXPANDED: f32 = 1008.0; // >= 1008: painel aberto; entre os dois: compacto
pub const TITLE_BAR_H: f32 = 32.0; // 48 quando há busca ou avatar na barra
pub const CONTENT_MAX_W: f32 = 1000.0; // largura máxima de leitura de uma página

// Movimento (segundos). Curva padrão: cubic-bezier(0,0,0,1) = desaceleração forte.
pub const ANIM_FASTER: f32 = 0.083; // miolo do slider, pequenos realces
pub const ANIM_FAST: f32 = 0.167; // toggle, hover, expander (é o `animation_time` do tema)
pub const ANIM_NORMAL: f32 = 0.250; // entrada de conteúdo
pub const NAV_OPEN_S: f32 = 0.2; // painel de navegação abrindo (SplitView)
pub const NAV_CLOSE_S: f32 = 0.1; // e fechando

// Textos fixos dos controles: o kit é em português (este arquivo é trocado numa atualização).
pub const TOGGLE_ON: &str = "Ativado";
pub const TOGGLE_OFF: &str = "Desativado";
/// `true` = NumberBox mostra e aceita vírgula decimal (1,5).
pub const DECIMAL_COMMA: bool = true;
