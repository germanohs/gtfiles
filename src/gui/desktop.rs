//! Integração com o desktop: área de transferência de arquivos, diálogos nativos, ícone e
//! atalho do aplicativo. Cada sistema tem seu próprio módulo, escolhido na compilação.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};
use std::sync::mpsc;

#[cfg(target_os = "linux")]
use self::linux as os;
#[cfg(target_os = "macos")]
use self::macos as os;
#[cfg(windows)]
pub use self::os::drag_out_of_window;
pub use self::os::{
    clipboard_copy_paths, clipboard_read_files, install_desktop_integration, script_font,
};
#[cfg(target_os = "linux")]
pub use self::os::{create_kwin_rule, event_loop_hook, is_kde, kwin_rule_state, running_on_x11};
#[cfg(windows)]
use self::windows as os;

#[cfg(not(target_os = "linux"))]
pub fn event_loop_hook(_prefer_x11: bool) -> Option<eframe::EventLoopBuilderHook> {
    None
}

/// No Windows a própria janela pode definir a posição, como no X11.
#[cfg(not(target_os = "linux"))]
pub fn running_on_x11(_prefer_x11: bool) -> bool {
    cfg!(windows)
}

#[cfg(not(target_os = "linux"))]
pub fn kwin_rule_state() -> KwinRule {
    KwinRule::Missing
}

#[cfg(not(target_os = "linux"))]
pub fn is_kde() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn create_kwin_rule(_title_prefix: &str, _x: i32, _y: i32) -> Result<bool, String> {
    Err(t!(
        "Esta opção usa as regras de janela do KDE Plasma.",
        "This option uses KDE Plasma window rules."
    )
    .into())
}

pub const APP_ID: &str = "br.gt.Files";

/// Conteúdo de arquivos na área de transferência do sistema.
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    /// `true` quando os arquivos foram recortados (mover ao colar).
    pub cut: bool,
    /// `false` quando não foi possível ler a área de transferência do sistema.
    pub readable: bool,
}

/// Finalidade de um diálogo nativo (o resultado volta para a interface com ela).
#[derive(Debug, Clone)]
pub enum DialogPurpose {
    DriveCredentials,
    DriveSource,
    DriveRestore(crate::app::drive::Remote, String),
    CopyAsRootTo(Vec<PathBuf>),
    CopyTo(Vec<PathBuf>),
    MoveTo(Vec<PathBuf>),
    MoveAsRootTo(Vec<PathBuf>),
    ExportTree(PathBuf),
    ExportResults { include_lines: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Folder,
    OpenFile,
    SaveFile,
}

pub enum DialogOutcome {
    Picked(DialogPurpose, PathBuf),
    Cancelled,
    /// Diálogo indisponível. A interface pede o caminho em um campo próprio.
    Unavailable(DialogPurpose, PathBuf),
}

pub struct NativeDialogs {
    tx: mpsc::Sender<DialogOutcome>,
    rx: mpsc::Receiver<DialogOutcome>,
}

impl Default for NativeDialogs {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }
}

impl NativeDialogs {
    pub fn pick_folder(
        &self,
        ctx: &eframe::egui::Context,
        title: &str,
        start: &Path,
        purpose: DialogPurpose,
    ) {
        self.run(ctx, title, start, purpose, DialogKind::Folder);
    }

    pub fn pick_file(
        &self,
        ctx: &eframe::egui::Context,
        title: &str,
        start: &Path,
        purpose: DialogPurpose,
    ) {
        self.run(ctx, title, start, purpose, DialogKind::OpenFile);
    }

    pub fn save_file(
        &self,
        ctx: &eframe::egui::Context,
        title: &str,
        suggested: &Path,
        purpose: DialogPurpose,
    ) {
        self.run(ctx, title, suggested, purpose, DialogKind::SaveFile);
    }

    fn run(
        &self,
        ctx: &eframe::egui::Context,
        title: &str,
        start: &Path,
        purpose: DialogPurpose,
        kind: DialogKind,
    ) {
        os::run_dialog(
            self.tx.clone(),
            ctx.clone(),
            title.to_string(),
            start.to_path_buf(),
            purpose,
            kind,
        );
    }

    pub fn poll(&self) -> Option<DialogOutcome> {
        self.rx.try_recv().ok()
    }
}

/// O eframe deste projeto não abre links. Só chamamos o navegador com endereços fixos ou com
/// URLs montadas e validadas pelo próprio app (login local do rclone, página da versão).
pub(super) fn open_in_browser(url: &str) {
    #[cfg(windows)]
    let _ = crate::platform::desktop::open_with_default_app(Path::new(url));
    #[cfg(unix)]
    {
        let opener = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let url = url.to_owned();
        std::thread::spawn(move || {
            let _ = std::process::Command::new(opener).arg(url).status();
        });
    }
}

pub const ICON_128: &[u8] = include_bytes!("../../assets/icons/br.gt.Files-128.png");

/// Situação da regra de janela do KWin que lembra a posição do GT Files.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum KwinRule {
    /// Não há regra para o app.
    Missing,
    /// O grupo da regra existe no arquivo, mas não está na lista de regras de `[General]`: o
    /// KWin ignora a regra. Guarda o id do grupo, para registrá-lo.
    Unregistered(String),
    /// Regra gravada e registrada.
    Active,
}
