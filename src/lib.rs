//! GT Files: gerenciador de arquivos para Linux, Windows e macOS.
#[macro_use]
pub mod i18n;

pub mod app;
pub mod build_info;
pub mod core;
pub mod platform;

#[cfg(feature = "gui")]
pub mod fluent;
#[cfg(feature = "gui")]
pub mod gui;
