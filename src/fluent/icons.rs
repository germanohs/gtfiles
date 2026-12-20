//! Ícones Phosphor (Regular, licença MIT) usados no projeto. O número é o codepoint do ícone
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
        APP_WINDOW = 0xE5DA,
        ARCHIVE = 0xE00C,
        ARROW_CLOCKWISE = 0xE036,
        ARROW_LEFT = 0xE058,
        ARROW_RIGHT = 0xE06C,
        ARROW_SQUARE_OUT = 0xE5DE,
        ARROW_UP = 0xE08E,
        ARROWS_CLOCKWISE = 0xE094,
        BROOM = 0xEC54,
        CARET_DOWN = 0xE136,
        CARET_RIGHT = 0xE13A,
        CARET_UP = 0xE13C,
        CHECK = 0xE182,
        CHECK_CIRCLE = 0xE184,
        CIRCLE_NOTCH = 0xEB44,
        CLIPBOARD = 0xE196,
        CLIPBOARD_TEXT = 0xE198,
        CLOCK = 0xE19A,
        COMPUTER_TOWER = 0xE548,
        COPY = 0xE1CA,
        CPU = 0xE610,
        DOWNLOAD_SIMPLE = 0xE20C,
        EJECT = 0xE212,
        EXPORT = 0xEAF0,
        EYE = 0xE220,
        EYE_SLASH = 0xE224,
        FILE = 0xE230,
        FILE_AUDIO = 0xEA20,
        FILE_CODE = 0xE914,
        FILE_CSV = 0xEB1C,
        FILE_DOC = 0xEB1E,
        FILE_IMAGE = 0xEA24,
        FILE_PDF = 0xE702,
        FILE_PLUS = 0xE236,
        FILE_RS = 0xEB28,
        FILE_TEXT = 0xE23A,
        FILE_VIDEO = 0xEA22,
        FILE_XLS = 0xEB22,
        FILE_ZIP = 0xE958,
        FOLDER = 0xE24A,
        FOLDER_OPEN = 0xE256,
        FOLDER_PLUS = 0xE258,
        FUNNEL = 0xE266,
        GEAR = 0xE270,
        GEAR_SIX = 0xE272,
        GLOBE = 0xE288,
        HARD_DRIVE = 0xE29E,
        HARD_DRIVES = 0xE2A0,
        HOUSE = 0xE2C2,
        INFO = 0xE2CE,
        KEY = 0xE2D6,
        LIGHTNING = 0xE2DE,
        LINK = 0xE2E2,
        LIST = 0xE2F0,
        LOCK = 0xE2FA,
        LOCK_OPEN = 0xE306,
        MAGNIFYING_GLASS = 0xE30C,
        PACKAGE = 0xE390,
        PALETTE = 0xE6C8,
        PENCIL_SIMPLE = 0xE3B4,
        PLUGS = 0xEB56,
        PLUGS_CONNECTED = 0xEB5A,
        PLUS = 0xE3D4,
        PUSH_PIN = 0xE3E2,
        ROCKET_LAUNCH = 0xE3FE,
        ROWS = 0xE5A2,
        SCISSORS = 0xEAE0,
        SHARE_NETWORK = 0xE408,
        SHIELD_CHECK = 0xE40C,
        SIDEBAR_SIMPLE = 0xEC24,
        SQUARES_FOUR = 0xE464,
        STACK = 0xE466,
        STAR = 0xE46A,
        STOP = 0xE46C,
        TERMINAL_WINDOW = 0xEAE8,
        TRASH = 0xE4A6,
        TREE_STRUCTURE = 0xE67C,
        UPLOAD_SIMPLE = 0xE4C0,
        USB = 0xE956,
        USER = 0xE4C2,
        WARNING = 0xE4E0,
        X = 0xE4F6,
        X_CIRCLE = 0xE4F8,
    }
}
