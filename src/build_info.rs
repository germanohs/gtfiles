//! Identificação da build, carimbada pelo `build.rs` a cada `cargo build --release`.

/// Nome do aplicativo.
pub const APP_NAME: &str = env!("GT_APP_NAME");
/// Versão (patch incrementado automaticamente a cada build release).
pub const APP_VERSION: &str = env!("GT_APP_VERSION");
/// Data e hora local da build (dd/mm/aaaa HH:MM:SS).
pub const BUILD_DATE: &str = env!("GT_BUILD_DATE");
/// Perfil de compilação (`release`, `debug` ou um perfil local como `rapido`).
pub const BUILD_PROFILE: &str = env!("GT_BUILD_PROFILE");
/// Versão do compilador usada.
pub const RUSTC_VERSION: &str = env!("GT_RUSTC_VERSION");
/// Alvo de compilação (ex.: x86_64-unknown-linux-gnu).
pub const BUILD_TARGET: &str = env!("GT_BUILD_TARGET");

/// "v0.0.1 · 08/12/2026 08:30:00"
pub const VERSION_LINE: &str = concat!("v", env!("GT_APP_VERSION"), " · ", env!("GT_BUILD_DATE"));

pub fn version_line() -> &'static str {
    VERSION_LINE
}
