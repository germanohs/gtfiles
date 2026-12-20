//! Caminhos comuns e regras de cada sistema.
pub use super::native::paths::*;
#[cfg(not(target_os = "macos"))]
use crate::core::models::Place;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

#[cfg(unix)]
pub fn fallback_root() -> PathBuf {
    PathBuf::from("/")
}

pub fn home_dir() -> PathBuf {
    std::env::home_dir()
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(fallback_root)
}

#[cfg(unix)]
pub fn uri_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(unix)]
pub fn path_from_uri(decoded: &str) -> PathBuf {
    PathBuf::from(decoded)
}

#[cfg(not(target_os = "macos"))]
pub fn default_places() -> Vec<Place> {
    vec![Place {
        name: t!("Início", "Home").to_string(),
        path: home_dir(),
    }]
}
