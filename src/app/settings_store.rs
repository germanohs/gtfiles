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
    config_name_for(exe_path().as_deref())
}

fn config_name_for(exe: Option<&Path>) -> String {
    let stem = exe
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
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
    let exe = exe_path();
    let name = config_name_for(exe.as_deref());
    #[cfg(not(target_os = "macos"))]
    if let Some(dir) = exe.as_deref().and_then(Path::parent) {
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
            .map(|m| {
                crate::core::paths::expand_user_path_with_home(
                    m,
                    &crate::platform::paths::home_dir(),
                )
            })
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                anchor_path()
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(xdg_dir)
            }),
    }
}

fn selected_path(settings: &ExplorerSettings, anchor: &Path) -> PathBuf {
    if settings.config_location == ConfigLocation::AppFolder {
        return anchor.to_owned();
    }
    dir_for(settings.config_location, settings.config_dir.as_deref())
        .join(anchor.file_name().unwrap_or_default())
}

fn resolve_anchor(anchor: PathBuf) -> (PathBuf, Option<ExplorerSettings>) {
    if !anchor.is_file() {
        return (anchor, None);
    }
    let settings = ExplorerSettings::load_from(&anchor);
    let target = selected_path(&settings, &anchor);
    let cached = (target == anchor).then_some(settings);
    (target, cached)
}

fn resolve() -> (PathBuf, Option<ExplorerSettings>) {
    match override_path() {
        Some(path) => (path, None),
        None => resolve_anchor(anchor_path()),
    }
}

/// Arquivo em uso, respeitando `--config`, `GT_CONFIG` e a escolha salva na âncora.
pub fn settings_path() -> PathBuf {
    resolve().0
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
    load_with_path().0
}

/// Se a âncora já é o arquivo em uso, aproveita a leitura feita ao descobrir o local.
pub(crate) fn load_with_path() -> (ExplorerSettings, PathBuf) {
    let (path, cached) = resolve();
    let settings = cached.unwrap_or_else(|| {
        migrate_into(&path);
        ExplorerSettings::load_from(&path)
    });
    (settings, path)
}

pub fn save_settings(settings: &mut ExplorerSettings) -> io::Result<()> {
    save_with_path(settings).map(drop)
}

/// Só atualiza a âncora quando o local foi escolhido nas preferências.
pub(crate) fn save_with_path(settings: &mut ExplorerSettings) -> io::Result<PathBuf> {
    let (target, anchor) = match override_path() {
        Some(p) => (p, None),
        None => {
            let anchor = anchor_path();
            (selected_path(settings, &anchor), Some(anchor))
        }
    };
    settings.save_to_with(&target, crate::platform::fs_ops::atomic_replace)?;
    if let Some(anchor) = anchor
        && anchor != target
    {
        let _ = settings.save_to_with(&anchor, crate::platform::fs_ops::atomic_replace);
    }
    Ok(target)
}

#[test]
fn reuse_only_the_settings_from_the_selected_file() {
    let temp = tempfile::tempdir().unwrap();
    let anchor = temp.path().join("renomeado.conf");
    let custom = temp.path().join("custom");
    assert!(resolve_anchor(anchor.clone()).1.is_none());
    let mut settings = ExplorerSettings::default();
    settings.save_to(&anchor).unwrap();
    let (target, cached) = resolve_anchor(anchor.clone());
    assert_eq!(target, anchor);
    assert!(cached.is_some());

    settings.config_location = ConfigLocation::Manual;
    settings.config_dir = Some(custom.display().to_string());
    settings.save_to(&anchor).unwrap();
    let (target, cached) = resolve_anchor(anchor);
    assert_eq!(target, custom.join("renomeado.conf"));
    assert!(cached.is_none());
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn anchor_stays_in_application_support() {
    let support = crate::platform::paths::home_dir().join("Library/Application Support/GTFiles");
    assert_eq!(anchor_path(), support.join(config_file_name()));
    assert_eq!(dir_for(ConfigLocation::AppFolder, None), support);
}
