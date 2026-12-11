//! Kit Fluent (WinUI 3) para egui/eframe 0.37. Veio da pasta skill-design-app-linux (comando
//! `fluent-kit`).
//!
//! `tokens` = valores do design, `theme` = tema e fontes, `widgets` = controles, `shell` = janela,
//! navegação, página e diálogo, `i18n` = idioma (português do Brasil e inglês), `icons` =
//! codepoints da fonte de ícones, `extra` = componentes deste projeto. Exemplos de uso prontos: `RECEITAS.md`, nesta pasta.
//!
//! Só `extra.rs` e `icons.rs` são do projeto. Os outros arquivos são trocados inteiros quando o
//! kit é atualizado: não os edite.

#![allow(dead_code, unused_imports)] // kit: nem todo app usa todos os tokens e controles

/// Versão do kit. A skill compara com a dela para saber se há atualização.
pub const KIT_VERSION: &str = "1.2";

mod extra;
mod i18n;
mod icons;
mod shell;
mod theme;
mod tokens;
mod widgets;

pub use extra::*;
pub use i18n::*;
pub use icons::*;
pub use shell::*;
pub use theme::*;
pub use tokens::*;
pub use widgets::*;
