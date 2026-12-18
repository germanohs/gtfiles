mod files;
pub mod parsers;
#[cfg(not(target_os = "linux"))]
pub mod samba_unavailable;
pub mod tools;
pub mod types;
#[cfg(unix)]
mod unix_copier;
#[cfg(unix)]
mod unix_fs_ops;
pub use types::*;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
use linux as native;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
use macos as native;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
use windows as native;

pub use native::{copier, desktop, elevation, fs_ops, network, paths, samba, storage};
