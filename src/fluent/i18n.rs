//! Idioma da interface: português do Brasil e inglês.
//!
//! O kit começa no idioma do sistema (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`; o KDE grava a
//! escolha da tela de Idioma em `LANGUAGE`): português se começar com
//! `pt`, inglês nos outros casos. A escolha do usuário entra com `set_language`, que vale já no
//! frame seguinte, sem reiniciar. Os textos do app passam por `t("Salvar", "Save")`: a função só
//! lê um atômico e devolve um dos dois textos, então pode ser chamada todo frame.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// Idioma da interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// Segue o idioma do sistema.
    #[default]
    System,
    /// Português do Brasil.
    PtBr,
    /// Inglês.
    En,
}

impl Language {
    /// As opções na ordem da lista de Configurações.
    pub const ALL: [Language; 3] = [Language::System, Language::PtBr, Language::En];

    /// Nome da opção para mostrar na lista. O nome de cada idioma fica no próprio idioma, como
    /// no Windows, para quem não lê o idioma atual achar o seu.
    pub fn label(self) -> &'static str {
        match self {
            Language::System => t("Padrão do sistema", "System default"),
            Language::PtBr => "Português (Brasil)",
            Language::En => "English",
        }
    }

    /// Código para gravar na configuração do app: "system", "pt-BR" ou "en".
    pub fn code(self) -> &'static str {
        match self {
            Language::System => "system",
            Language::PtBr => "pt-BR",
            Language::En => "en",
        }
    }

    /// O contrário de `code`. Aceita também "pt", "pt_BR.UTF-8", "en_US" etc.
    pub fn from_code(code: &str) -> Language {
        let c = code.trim().to_ascii_lowercase();
        if c.starts_with("pt") {
            Language::PtBr
        } else if c.starts_with("en") {
            Language::En
        } else {
            Language::System
        }
    }
}

// 0 = segue o sistema, 1 = português, 2 = inglês.
static CHOICE: AtomicU8 = AtomicU8::new(0);
// 0 = ainda não lido, 1 = português, 2 = inglês.
static SYSTEM: AtomicU8 = AtomicU8::new(0);

/// Idioma do sistema, lido das variáveis de ambiente uma vez só.
pub fn system_language() -> Language {
    match SYSTEM.load(Relaxed) {
        1 => return Language::PtBr,
        2 => return Language::En,
        _ => {}
    }
    // FLUENT_LANG (pt-BR ou en) só para testar o app noutro idioma sem mexer no sistema.
    let env = ["FLUENT_LANG", "LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX");
    let pt = env.is_some_and(|v| v.to_ascii_lowercase().starts_with("pt"));
    SYSTEM.store(if pt { 1 } else { 2 }, Relaxed);
    if pt { Language::PtBr } else { Language::En }
}

/// Troca o idioma da interface. `Language::System` volta a seguir o sistema.
pub fn set_language(lang: Language) {
    CHOICE.store(
        match lang {
            Language::System => 0,
            Language::PtBr => 1,
            Language::En => 2,
        },
        Relaxed,
    );
}

/// A escolha feita com `set_language` (pode ser `System`).
pub fn language_choice() -> Language {
    match CHOICE.load(Relaxed) {
        1 => Language::PtBr,
        2 => Language::En,
        _ => Language::System,
    }
}

/// O idioma em uso agora: `PtBr` ou `En`, nunca `System`.
pub fn language() -> Language {
    match language_choice() {
        Language::System => system_language(),
        l => l,
    }
}

/// Texto no idioma em uso: `t("Salvar", "Save")`. Português primeiro, inglês depois.
pub fn t<'a>(pt_br: &'a str, en: &'a str) -> &'a str {
    if language() == Language::PtBr { pt_br } else { en }
}

/// `true` quando o idioma em uso escreve números com vírgula decimal (1,5).
pub fn decimal_comma() -> bool {
    language() == Language::PtBr
}
