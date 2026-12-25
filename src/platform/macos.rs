//! Implementação para macOS.
pub mod copier;
pub mod desktop;
pub mod elevation;
pub mod fs_ops;
pub mod network;
pub mod paths;
pub mod storage;
pub mod watch;

pub use super::samba_unavailable as samba;
