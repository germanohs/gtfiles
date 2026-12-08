//! Ícones Phosphor (Regular, licença MIT) usados com frequência. O número é o codepoint do ícone
//! na fonte `Phosphor.ttf`; cada `icon::NOME` é um `&str` de um caractere.
//! Para outro ícone, procure `.ph-<nome>:before` no `style.css` do pacote
//! (github.com/phosphor-icons/web, src/regular) e acrescente uma linha `NOME = 0x....,` abaixo.
//! Nunca chute um codepoint.

/// Declara as constantes: `NOME = 0xE2C2,` vira `pub const NOME: &str` com aquele caractere.
macro_rules! icons {
    ($($name:ident = $cp:literal,)*) => {
        $(pub const $name: &str = glyph(&[
            0xE0 | ($cp >> 12) as u8,
            0x80 | (($cp >> 6) & 0x3F) as u8,
            0x80 | ($cp & 0x3F) as u8,
        ]);)*
    };
}

/// Os três bytes UTF-8 de um codepoint entre U+0800 e U+FFFF (toda a fonte Phosphor está aí).
const fn glyph(utf8: &'static [u8; 3]) -> &'static str {
    match core::str::from_utf8(utf8) {
        Ok(s) => s,
        Err(_) => panic!("codepoint de ícone fora de U+0800..=U+FFFF"),
    }
}

pub mod icon {
    use super::glyph;

    icons! {
        HOUSE = 0xE2C2,
        GEAR = 0xE270,
        LIST = 0xE2F0,
        MAGNIFYING_GLASS = 0xE30C,
        PLUS = 0xE3D4,
        MINUS = 0xE32A,
        X = 0xE4F6,
        CHECK = 0xE182,
        TRASH = 0xE4A6,
        PENCIL_SIMPLE = 0xE3B4,
        FLOPPY_DISK = 0xE248,
        FOLDER = 0xE24A,
        FOLDER_OPEN = 0xE256,
        FILE = 0xE230,
        FILE_TEXT = 0xE23A,
        ARROW_LEFT = 0xE058,
        ARROW_RIGHT = 0xE06C,
        ARROW_UP = 0xE08E,
        ARROW_DOWN = 0xE03E,
        ARROWS_CLOCKWISE = 0xE094,
        CARET_DOWN = 0xE136,
        CARET_UP = 0xE13C,
        CARET_LEFT = 0xE138,
        CARET_RIGHT = 0xE13A,
        COPY = 0xE1CA,
        CLIPBOARD = 0xE196,
        EXPORT = 0xEAF0,
        DOWNLOAD_SIMPLE = 0xE20C,
        UPLOAD_SIMPLE = 0xE4C0,
        FUNNEL = 0xE266,
        SORT_ASCENDING = 0xE444,
        DOTS_THREE = 0xE1FE,
        INFO = 0xE2CE,
        WARNING = 0xE4E0,
        WARNING_CIRCLE = 0xE4E2,
        CHECK_CIRCLE = 0xE184,
        X_CIRCLE = 0xE4F8,
        QUESTION = 0xE3E8,
        PLAY = 0xE3D0,
        PAUSE = 0xE39E,
        STOP = 0xE46C,
        CPU = 0xE610,
        MEMORY = 0xE9C4,
        HARD_DRIVES = 0xE2A0,
        TERMINAL_WINDOW = 0xEAE8,
        MONITOR = 0xE32E,
        MOON = 0xE330,
        SUN = 0xE472,
        PALETTE = 0xE6C8,
        USER = 0xE4C2,
        LOCK = 0xE2FA,
        EYE = 0xE220,
        EYE_SLASH = 0xE224,
        STAR = 0xE46A,
        BELL = 0xE0CE,
        SQUARES_FOUR = 0xE464,
        TABLE = 0xE476,
        CHART_LINE = 0xE154,
        CLOCK = 0xE19A,
        CALENDAR_BLANK = 0xE10A,
        GLOBE = 0xE288,
        WIFI_HIGH = 0xE4EA,
        POWER = 0xE3DA,
        PLUG = 0xE946,
        LINK = 0xE2E2,
        APP_WINDOW = 0xE5DA,
        SLIDERS = 0xE432,
    }
}
