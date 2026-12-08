pub mod types;

#[cfg(not(windows))]
pub mod linux;
#[cfg(windows)]
pub mod windows;

pub use types::*;

#[cfg(not(windows))]
pub use linux::{copier, desktop, elevation, fs_ops, network, paths, samba, storage, tools};
#[cfg(windows)]
pub use windows::{copier, desktop, elevation, fs_ops, network, paths, samba, storage, tools};

// Always expose Linux/pure storage parsers for cross-platform unit tests.
pub mod parsers;
