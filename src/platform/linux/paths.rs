//! Pastas de configuração e regras de caminho do Linux.
use std::env;
use std::path::{Path, PathBuf};

use crate::platform::paths::home_dir;

/// `path` é `parent` ou está dentro dele? Os dois já normalizados.
pub fn path_within(path: &Path, parent: &Path) -> bool {
    path == parent || path.starts_with(parent)
}

pub fn settings_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("gt-files").join("settings.json")
}

pub fn state_dir() -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("state"));
    base.join("gt-files")
}

pub fn error_log_path() -> PathBuf {
    state_dir().join("last-error.log")
}

pub fn xdg_data_home() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
}

/// Como um nome de destino é guardado na lista de nomes já tomados por uma operação: no Linux,
/// o próprio caminho (maiúsculas e minúsculas são nomes diferentes).
pub fn name_key(path: &Path) -> PathBuf {
    path.to_path_buf()
}
