use crate::core::models::Place;
use std::env;
use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let drive = env::var_os("HOMEDRIVE")?;
            let path = env::var_os("HOMEPATH")?;
            let mut full = PathBuf::from(drive);
            full.push(path);
            Some(full)
        })
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

pub fn settings_path() -> PathBuf {
    let base = env::var_os("APPDATA")
        .or_else(|| env::var_os("LOCALAPPDATA"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(home_dir);
    base.join("GTFiles").join("settings.json")
}

pub fn error_log_path() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("APPDATA"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(home_dir);
    base.join("GTFiles").join("last-error.log")
}

pub fn default_places() -> Vec<Place> {
    vec![Place {
        name: t!("Início", "Home").to_string(),
        path: home_dir(),
        icon_name: "user-home-symbolic".to_string(),
    }]
}

/// Como um nome de destino é guardado na lista de nomes já tomados por uma operação. O Windows
/// não distingue maiúsculas de minúsculas: `Foo` e `foo` são o mesmo destino. Dobrar um pouco
/// além do que o NTFS dobra só custa um "(2)" a mais.
pub fn name_key(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_lowercase())
}

#[cfg(test)]
mod tests {
    use crate::core::paths::unique_path;

    #[test]
    fn names_differing_only_by_case_get_unique_targets() {
        let mut reserved = std::collections::HashSet::new();
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().simple().to_string());
        let first = unique_path(&dir.join("Relatório"), true, &mut reserved);
        let second = unique_path(&dir.join("RELATÓRIO"), true, &mut reserved);
        assert_eq!(first.file_name().unwrap(), "Relatório");
        assert_eq!(second.file_name().unwrap(), "RELATÓRIO (2)");
    }
}
