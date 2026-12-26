//! Caminhos locais do Linux.
use std::path::Path;
use std::path::PathBuf;

pub use super::linux::paths::*;

pub fn fallback_root() -> PathBuf {
    PathBuf::from("/")
}

pub fn home_dir() -> PathBuf {
    std::env::home_dir()
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(fallback_root)
}

pub fn uri_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn path_from_uri(decoded: &str) -> PathBuf {
    PathBuf::from(decoded)
}
