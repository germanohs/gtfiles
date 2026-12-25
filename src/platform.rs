//! O que muda de um sistema para outro. O módulo do sistema em uso é escolhido na compilação.
mod files;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod paths;
#[cfg(not(target_os = "linux"))]
pub mod samba_unavailable;
pub mod tools;
pub mod types;
#[cfg(unix)]
mod unix_copier;
#[cfg(unix)]
mod unix_fs_ops;
#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
use self::linux as native;
#[cfg(target_os = "macos")]
use self::macos as native;
pub use self::native::{copier, desktop, elevation, fs_ops, network, samba, storage};
pub use self::types::*;
#[cfg(windows)]
use self::windows as native;
