//! Onde ficam as preferências.
//!
//! O arquivo se chama sempre `<nome do executável>.conf` (ex.: `GTFiles.conf`; se o binário
//! for renomeado para `gt`, vira `gt.conf`).
//!
//! * **Âncora**: guarda também a escolha de local (`ConfigLocation`). No macOS fica sempre em
//!   `~/Library/Application Support/GTFiles` para preservar a assinatura do pacote `.app`.
//!   Nos demais sistemas, fica junto do executável ou na pasta de configuração do usuário.
//! * **Local escolhido** (Preferências): pasta do aplicativo (padrão), pasta corrente (diretório de
//!   trabalho de onde o app foi iniciado) ou uma pasta informada manualmente.
//! * Linha de comando / ambiente têm prioridade: `--config <arquivo>` ou `GT_CONFIG=<arquivo>`.
//! * Primeira execução: importa o antigo `settings.json` da pasta de configuração do usuário.
use crate::core::settings::{ConfigLocation, ExplorerSettings};
#[cfg(not(target_os = "macos"))]
use crate::platform::fs_ops::dir_is_writable;
use std::io;
use std::path::{Path, PathBuf};

fn exe_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    // Se o binário foi apagado/recompilado com o app aberto, o Linux devolve "<exe> (deleted)":
    // sem tirar o sufixo, a configuração iria para "GTFiles (deleted).conf".
    let exe = match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(clean) => PathBuf::from(clean),
        None => exe,
    };
    Some(std::fs::canonicalize(&exe).unwrap_or(exe))
}

/// `<nome do executável>.conf`.
pub fn config_file_name() -> String {
    let stem = exe_path()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "GTFiles".to_string());
    format!("{stem}.conf")
}

fn xdg_dir() -> PathBuf {
    crate::platform::paths::settings_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Arquivo âncora, sempre fora do pacote de aplicativos no macOS.
pub fn anchor_path() -> PathBuf {
    let name = config_file_name();
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = exe_path().as_deref().and_then(Path::parent) {
        let file = dir.join(&name);
        if file.exists() || dir_is_writable(dir) {
            return file;
        }
    }
    xdg_dir().join(name)
}

/// Caminho XDG (`settings.json`): reserva lida na primeira execução.
pub fn legacy_settings_path() -> PathBuf {
    crate::platform::paths::settings_path()
}

fn override_path() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        let s = a.to_string_lossy();
        if s == "--config" {
            return args.next().map(PathBuf::from);
        }
        if let Some(v) = s.strip_prefix("--config=") {
            return Some(PathBuf::from(v));
        }
    }
    std::env::var_os("GT_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Pasta onde o arquivo fica para um dado modo.
pub fn dir_for(location: ConfigLocation, manual: Option<&str>) -> PathBuf {
    match location {
        ConfigLocation::AppFolder => anchor_path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(xdg_dir),
        ConfigLocation::WorkingDir => std::env::current_dir().unwrap_or_else(|_| xdg_dir()),
        ConfigLocation::Manual => manual
            .map(|m| crate::core::paths::expand_user_path_with_home(m, &crate::platform::paths::home_dir()))
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| anchor_path().parent().map(Path::to_path_buf).unwrap_or_else(xdg_dir)),
    }
}

/// Arquivo de configuração em uso (respeitando `--config`, `GT_CONFIG` e a escolha salva na âncora).
pub fn settings_path() -> PathBuf {
    if let Some(p) = override_path() {
        return p;
    }
    let anchor = anchor_path();
    let choice = std::fs::read_to_string(&anchor)
        .ok()
        .and_then(|raw| serde_json::from_str::<ExplorerSettings>(&raw).ok())
        .map(|s| (s.config_location, s.config_dir));
    match choice {
        Some((loc, dir)) if loc != ConfigLocation::AppFolder => {
            dir_for(loc, dir.as_deref()).join(config_file_name())
        }
        _ => anchor,
    }
}

pub fn error_log_path() -> PathBuf {
    crate::platform::paths::error_log_path()
}

/// Primeira execução: traz as preferências de onde estiverem (âncora, nomes antigos, XDG).
fn migrate_into(target: &Path) {
    if target.exists() {
        return;
    }
    let mut candidates = vec![anchor_path()];
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = exe_path().as_deref().and_then(Path::parent) {
        candidates.push(dir.join("GTFiles.conf"));
    }
    candidates.push(legacy_settings_path());
    for c in candidates {
        if c != target
            && let Ok(bytes) = std::fs::read(&c)
        {
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(target, bytes);
            return;
        }
    }
}

pub fn load_settings() -> ExplorerSettings {
    let path = settings_path();
    migrate_into(&path);
    ExplorerSettings::load_from(&path)
}

/// Grava no local escolhido e mantém a âncora atualizada (ela guarda a escolha de local).
pub fn save_settings(settings: &mut ExplorerSettings) -> io::Result<()> {
    let target = match override_path() {
        Some(p) => p,
        None if settings.config_location == ConfigLocation::AppFolder => anchor_path(),
        None => dir_for(settings.config_location, settings.config_dir.as_deref()).join(config_file_name()),
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    settings.save_to_with(&target, crate::platform::fs_ops::atomic_replace)?;
    let anchor = anchor_path();
    if anchor != target && override_path().is_none() {
        let _ = settings.save_to_with(&anchor, crate::platform::fs_ops::atomic_replace);
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn anchor_stays_in_application_support() {
    let support = crate::platform::paths::home_dir().join("Library/Application Support/GTFiles");
    assert_eq!(anchor_path(), support.join(config_file_name()));
    assert_eq!(dir_for(ConfigLocation::AppFolder, None), support);
}
