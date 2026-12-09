use crate::core::models::Place;
use std::env;
use std::path::{Path, PathBuf};

pub fn fallback_root() -> PathBuf {
    PathBuf::from("/")
}

/// `path` é `parent` ou está dentro dele? Os dois já normalizados.
pub fn path_within(path: &Path, parent: &Path) -> bool {
    path == parent || path.starts_with(parent)
}

/// O caminho como vai em um endereço `file://`, antes de codificar.
pub fn uri_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// O caminho local de um endereço `file://` já decodificado.
pub fn path_from_uri(decoded: &str) -> PathBuf {
    PathBuf::from(decoded)
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn settings_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("gt-files").join("settings.json")
}

pub fn error_log_path() -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("state"));
    base.join("gt-files").join("last-error.log")
}

pub fn xdg_data_home() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
}

pub fn default_places() -> Vec<Place> {
    vec![Place {
        name: t!("Início", "Home").to_string(),
        path: home_dir(),
        icon_name: "user-home-symbolic".to_string(),
    }]
}

/// Como um nome de destino é guardado na lista de nomes já tomados por uma operação: no Linux,
/// o próprio caminho (maiúsculas e minúsculas são nomes diferentes).
pub fn name_key(path: &Path) -> PathBuf {
    path.to_path_buf()
}
