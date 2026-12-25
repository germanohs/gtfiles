//! Implementação para Windows.
pub mod copier;
pub mod desktop;
pub mod elevation;
pub mod fs_ops;
pub mod network;
mod nt;
pub mod paths;
pub mod storage;

pub use super::samba_unavailable as samba;
