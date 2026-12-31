//! Onde ficam as preferências.
//!
//! O arquivo se chama sempre `<nome do executável>.conf` (ex.: `GTFiles.conf`; se o binário
//! for renomeado para `gt`, vira `gt.conf`).
//!
//! * A âncora guarda a escolha de local (`ConfigLocation`). Fica ao lado do executável ou na pasta
//!   de configuração do usuário.
//! * **Local escolhido** (Preferências): pasta do aplicativo (padrão), pasta corrente (diretório de
//!   trabalho de onde o app foi iniciado) ou uma pasta informada manualmente.
//! * Linha de comando / ambiente têm prioridade: `--config <arquivo>` ou `GT_CONFIG=<arquivo>`.
//! * Primeira execução: importa o antigo `settings.json` da pasta de configuração do usuário.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use crate::core::settings::{ConfigLocation, ExplorerSettings};
use crate::platform::fs_ops::dir_is_writable;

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

/// Arquivo âncora das preferências.
pub fn anchor_path() -> PathBuf {
    let exe = exe_path();
    let name = config_name_for(exe.as_deref());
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

/// A mudança do local das preferências conserva o histórico da mesma instalação.
/// Uma substituição por --config ou GT_CONFIG tem seu próprio perfil.
pub fn history_location(folder: Option<&str>, days: u32) -> super::history::Location {
    let old = super::history::history_path(&override_path().unwrap_or_else(anchor_path));
    let base = match folder {
        Some(dir) => Some(dir_for(ConfigLocation::Manual, Some(dir))),
        None => exe_path()
            .and_then(|p| p.parent().map(Path::to_owned))
            .filter(|dir| dir_is_writable(dir) || dir.join("Historico").is_dir()),
    };
    let path = base.map_or_else(
        || old.clone(),
        |p| p.join("Historico").join(old.file_name().unwrap()),
    );
    super::history::Location {
        path,
        days,
        legacy: folder.is_none().then_some(old),
    }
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

fn resolve() -> (PathBuf, Option<ExplorerSettings>, Option<PathBuf>) {
    match override_path() {
        Some(path) => (path, None, None),
        None => {
            let anchor = anchor_path();
            let (target, cached) = resolve_anchor(anchor.clone());
            (target, cached, Some(anchor))
        }
    }
}

pub fn error_log_path() -> PathBuf {
    crate::platform::paths::error_log_path()
}

/// Primeira execução: traz as preferências de onde estiverem (âncora, nomes antigos, XDG).
fn migrate_into(target: &Path, anchor: Option<PathBuf>) {
    if target.exists() {
        return;
    }
    let mut candidates = vec![anchor.unwrap_or_else(anchor_path)];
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

/// Se a âncora já é o arquivo em uso, aproveita a leitura feita ao descobrir o local.
pub(crate) fn load_with_path() -> (ExplorerSettings, PathBuf) {
    let (path, cached, anchor) = resolve();
    let settings = cached.unwrap_or_else(|| {
        migrate_into(&path, anchor);
        ExplorerSettings::load_from(&path)
    });
    (settings, path)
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

/// Grava as preferências numa thread própria, na ordem dos pedidos. Os pedidos que chegam
/// durante uma gravação se juntam: só o mais novo vai para o disco.
pub(crate) struct SettingsWriter {
    tx: mpsc::Sender<ExplorerSettings>,
    thread: std::thread::JoinHandle<()>,
}

impl SettingsWriter {
    pub(crate) fn spawn(
        mut write: impl FnMut(ExplorerSettings) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("gt-settings".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    write(rx.try_iter().last().unwrap_or(first));
                }
            })?;
        Ok(Self { tx, thread })
    }

    /// `false` se a thread parou: quem chamou grava direto.
    pub(crate) fn send(&self, settings: ExplorerSettings) -> bool {
        self.tx.send(settings).is_ok()
    }

    /// Fecha a fila e espera a última gravação.
    pub(crate) fn finish(self) {
        drop(self.tx);
        let _ = self.thread.join();
    }
}

#[test]
fn settings_writer_keeps_order_and_skips_stale_pending_versions() {
    use std::sync::{Arc, Mutex};
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let written = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&written);
    let writer = SettingsWriter::spawn(move |s| {
        log.lock().unwrap().push(s.last_active_tab);
        // A primeira gravação fica presa até as próximas entrarem na fila.
        if s.last_active_tab == 1 {
            started.send(()).unwrap();
            wait_release.recv().unwrap();
        }
    })
    .unwrap();
    let tab = |last_active_tab| ExplorerSettings {
        last_active_tab,
        ..Default::default()
    };
    assert!(writer.send(tab(1)));
    wait_started.recv().unwrap();
    assert!(writer.send(tab(2)));
    assert!(writer.send(tab(3)));
    release.send(()).unwrap();
    writer.finish();
    assert_eq!(*written.lock().unwrap(), vec![1, 3]);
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

#[test]
fn historico_padrao_usa_o_diretorio_do_executavel_quando_gravavel() {
    let prefs = ExplorerSettings::default();
    assert_eq!(prefs.history_retention_days, 0);
    assert!(prefs.history_dir.is_none());
    let location = history_location(None, 0);
    let exe = exe_path().unwrap();
    let base = exe.parent().unwrap();
    if dir_is_writable(base) {
        assert_eq!(location.path.parent().unwrap(), base.join("Historico"));
    }
    assert_eq!(
        location.path.file_name(),
        location.legacy.unwrap().file_name()
    );
}
