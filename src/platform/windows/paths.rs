use crate::core::models::Place;
use std::env;
use std::path::{Path, PathBuf};

/// A raiz do disco do sistema (`C:\` em quase toda instalação).
pub fn fallback_root() -> PathBuf {
    let drive = env::var("SystemDrive").ok().filter(|d| d.len() == 2 && d.ends_with(':'));
    PathBuf::from(format!("{}\\", drive.as_deref().unwrap_or("C:")))
}

/// `path` é `parent` ou está dentro dele? Os dois já normalizados; sem distinguir maiúsculas de
/// minúsculas, como o Windows.
pub fn path_within(path: &Path, parent: &Path) -> bool {
    let ps = path.to_string_lossy().to_ascii_lowercase();
    let pars = parent.to_string_lossy().to_ascii_lowercase();
    if ps == pars {
        return true;
    }
    let pars_sep = if pars.ends_with('\\') || pars.ends_with('/') { pars } else { format!("{pars}\\") };
    ps.starts_with(&pars_sep)
}

/// O caminho como vai em um endereço `file://`, antes de codificar: `C:\a` vira `/C:/a`.
pub fn uri_path(path: &Path) -> String {
    let slashed = path.to_string_lossy().replace('\\', "/");
    if slashed.starts_with('/') { slashed } else { format!("/{slashed}") }
}

/// O caminho local de um endereço `file://` já decodificado: `/C:/a` vira `C:\a`.
pub fn path_from_uri(decoded: &str) -> PathBuf {
    let bytes = decoded.as_bytes();
    let has_drive = bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':';
    PathBuf::from(if has_drive { &decoded[1..] } else { decoded }.replace('/', "\\"))
}

/// Pastas de fontes do usuário e do sistema, na ordem de preferência (é onde mora a Segoe UI).
pub fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
    }
    dirs.push(PathBuf::from(env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts"));
    dirs
}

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
