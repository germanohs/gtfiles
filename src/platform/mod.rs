pub mod types;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

pub use types::*;

#[cfg(target_os = "linux")]
pub use linux::{copier, desktop, elevation, fs_ops, network, paths, samba, storage, tools};
#[cfg(target_os = "macos")]
pub use macos::{copier, desktop, elevation, fs_ops, network, paths, samba, storage, tools};
#[cfg(windows)]
pub use windows::{copier, desktop, elevation, fs_ops, network, paths, samba, storage, tools};

// Always expose Linux/pure storage parsers for cross-platform unit tests.
pub mod parsers;
