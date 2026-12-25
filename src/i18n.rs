//! Idiomas da interface: português e inglês.
//!
//! Cada texto fica no ponto de uso, nas duas línguas: `t!("Copiar", "Copy")` devolve um
//! `&'static str` e `tf!("{n} itens", "{n} items")` faz o `format!` da língua ativa (o
//! compilador confere os dois moldes). O idioma é global e pode mudar com o app aberto: o que
//! é desenhado a cada quadro muda na hora; textos já guardados (status, operações) não.
// shortcut: duas línguas fixas em cada chamada; para uma terceira, trocar as macros por um catálogo.
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
}

// Português até alguém chamar `set`: é o que os testes do projeto esperam.
static EN: AtomicBool = AtomicBool::new(false);

pub fn set(lang: Lang) {
    EN.store(lang == Lang::En, Ordering::Relaxed);
    // Os textos dos controles do kit (Ativado/On, Limpar/Clear...) seguem a mesma escolha.
    #[cfg(feature = "gui")]
    crate::fluent::set_language(if lang == Lang::En {
        crate::fluent::Language::En
    } else {
        crate::fluent::Language::PtBr
    });
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// Idioma de um locale como `pt_BR.UTF-8`: português se a língua for `pt`, inglês no resto.
pub fn from_locale(locale: &str) -> Lang {
    let lang = locale
        .trim()
        .split(['_', '-', '.', '@'])
        .next()
        .unwrap_or("");
    if lang.eq_ignore_ascii_case("pt") {
        Lang::Pt
    } else {
        Lang::En
    }
}

/// Idioma do sistema, perguntado do jeito de cada um.
pub fn system() -> Lang {
    crate::platform::desktop::system_language()
}

/// Texto fixo na língua ativa: `t!("português", "english")`.
#[macro_export]
macro_rules! t {
    ($pt:literal, $en:literal) => {
        if $crate::i18n::is_en() { $en } else { $pt }
    };
}

/// `format!` na língua ativa: `tf!("{n} itens", "{n} items")`. Os argumentos valem para os dois moldes.
#[macro_export]
macro_rules! tf {
    ($pt:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::is_en() { format!($en $(, $($arg)*)?) } else { format!($pt $(, $($arg)*)?) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_decides_the_language() {
        for pt in ["pt", "pt_BR", "pt_BR.UTF-8", "pt-PT", "PT_br", "pt@euro"] {
            assert_eq!(from_locale(pt), Lang::Pt, "{pt}");
        }
        for en in ["en_US.UTF-8", "C", "POSIX", "", "es_ES", "ptx", "de"] {
            assert_eq!(from_locale(en), Lang::En, "{en}");
        }
    }
}
