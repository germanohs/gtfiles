use crate::core::models::Place;
use std::env;
use std::path::PathBuf;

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
