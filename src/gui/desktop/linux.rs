//! Integração com o desktop Linux: diálogos nativos (KDE `kdialog` / GNOME `zenity`), registro
//! do ícone e do lançador `.desktop` e escolha entre X11 e Wayland.
mod clipboard;
mod kwin;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

pub use self::clipboard::{clipboard_copy_paths, clipboard_read_files};
pub use self::kwin::{create_kwin_rule, is_kde, kwin_rule_state};
use super::{APP_ID, DialogKind, DialogOutcome, DialogPurpose, ICON_128};
use crate::platform::tools::has_command;

fn run_capture(cmd: &str, args: &[&str]) -> Option<String> {
    if !has_command(cmd) {
        return None;
    }
    let out = Command::new(cmd)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Abre o diálogo nativo (`kdialog` ou `zenity`) em uma thread e devolve o resultado pelo canal.
pub(super) fn run_dialog(
    tx: mpsc::Sender<DialogOutcome>,
    ctx: eframe::egui::Context,
    title: String,
    start: PathBuf,
    purpose: DialogPurpose,
    kind: DialogKind,
) {
    std::thread::spawn(move || {
        let outcome = match dialog_command(&title, &start, &purpose, kind) {
            None => DialogOutcome::Unavailable(purpose, start),
            Some(mut command) => match command.output() {
                Ok(out) if out.status.success() => picked_path(out.stdout)
                    .map_or(DialogOutcome::Cancelled, |path| {
                        DialogOutcome::Picked(purpose, path)
                    }),
                _ => DialogOutcome::Cancelled,
            },
        };
        let _ = tx.send(outcome);
        ctx.request_repaint();
    });
}

/// `None` quando o sistema não tem `kdialog` nem `zenity`.
fn dialog_command(
    title: &str,
    start: &Path,
    purpose: &DialogPurpose,
    kind: DialogKind,
) -> Option<Command> {
    let start = start.to_string_lossy();
    let credentials = matches!(purpose, DialogPurpose::DriveCredentials);
    if has_command("kdialog") {
        let mut c = Command::new("kdialog");
        c.arg("--title").arg(title);
        let action = match kind {
            DialogKind::Folder => "--getexistingdirectory",
            DialogKind::OpenFile => "--getopenfilename",
            DialogKind::SaveFile => "--getsavefilename",
        };
        c.arg(action).arg(&*start);
        if credentials {
            c.arg("*.json|Google OAuth (*.json)");
        }
        return Some(c);
    }
    if !has_command("zenity") {
        return None;
    }
    let mut c = Command::new("zenity");
    c.arg("--file-selection").arg(format!("--title={title}"));
    match kind {
        DialogKind::SaveFile => {
            c.arg("--save").arg("--confirm-overwrite");
        }
        DialogKind::Folder => {
            c.arg("--directory");
        }
        DialogKind::OpenFile if credentials => {
            c.arg("--file-filter=Google OAuth | *.json");
        }
        DialogKind::OpenFile => {}
    }
    if kind == DialogKind::OpenFile {
        c.arg(format!("--filename={start}/"));
    } else {
        c.arg(format!("--filename={start}"));
    }
    Some(c)
}

/// Só a quebra de linha final sai: espaços nas pontas e bytes fora do UTF-8 fazem parte do nome
/// escolhido.
fn picked_path(mut bytes: Vec<u8>) -> Option<PathBuf> {
    while bytes.last().is_some_and(|b| matches!(b, b'\n' | b'\r')) {
        bytes.pop();
    }
    (!bytes.is_empty()).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

fn write_if_changed(path: &Path, bytes: &[u8]) {
    if let Ok(existing) = std::fs::read(path)
        && existing == bytes
    {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

const ICON_SVG: &[u8] = include_bytes!("../../../assets/icons/br.gt.Files.svg");
const ICON_256: &[u8] = include_bytes!("../../../assets/icons/br.gt.Files-256.png");
const ICON_64: &[u8] = include_bytes!("../../../assets/icons/br.gt.Files-64.png");

/// Arquivo da fonte que o fontconfig escolhe para o idioma (`he`, `ar`).
pub fn script_font(lang: &str) -> Option<PathBuf> {
    // shortcut: sem `fc-match` não há fonte extra, procurar caminhos conhecidos se faltar.
    run_capture("fc-match", &["-f", "%{file}", &format!(":lang={lang}")]).map(PathBuf::from)
}

/// Instala o ícone no tema hicolor do usuário e o lançador `.desktop` (só para o binário release).
/// Roda em segundo plano para não atrasar a abertura da janela.
pub fn install_desktop_integration() {
    std::thread::spawn(|| {
        let data_home = crate::platform::paths::xdg_data_home();
        let hicolor = data_home.join("icons").join("hicolor");
        write_if_changed(
            &hicolor.join("scalable/apps").join(format!("{APP_ID}.svg")),
            ICON_SVG,
        );
        write_if_changed(
            &hicolor.join("256x256/apps").join(format!("{APP_ID}.png")),
            ICON_256,
        );
        write_if_changed(
            &hicolor.join("128x128/apps").join(format!("{APP_ID}.png")),
            ICON_128,
        );
        write_if_changed(
            &hicolor.join("64x64/apps").join(format!("{APP_ID}.png")),
            ICON_64,
        );
        if let Ok(exe) = std::env::current_exe()
            && let Some(content) = desktop_entry(&exe.to_string_lossy())
        {
            write_if_changed(
                &data_home
                    .join("applications")
                    .join(format!("{APP_ID}.desktop")),
                content.as_bytes(),
            );
        }
    });
}

/// O lançador para o executável `exe`; nenhum para as compilações de desenvolvimento.
fn desktop_entry(exe: &str) -> Option<String> {
    if exe.contains("/deps/") || exe.contains("/examples/") || exe.contains("/debug/") {
        return None;
    }
    let exec = if exe.contains(' ') {
        format!("\"{}\"", exe.replace('"', "\\\""))
    } else {
        exe.to_owned()
    };
    Some(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=GT Files\n\
         GenericName=File Manager\n\
         GenericName[pt]=Gerenciador de Arquivos\n\
         GenericName[pt_BR]=Gerenciador de Arquivos\n\
         Comment=High-performance multithreaded file manager for Windows and Linux\n\
         Comment[pt]=Explorador de arquivos multithread de alto desempenho para Windows e Linux\n\
         Comment[pt_BR]=Explorador de arquivos multithread de alto desempenho para Windows e Linux\n\
         Exec={exec} %U\nIcon={APP_ID}\nTerminal=false\n\
         Categories=System;FileTools;FileManager;Utility;\nStartupNotify=true\n\
         StartupWMClass={APP_ID}\nMimeType=inode/directory;\n\
         Keywords=files;explorer;arquivos;pastas;pesquisa;7zip;copia;\n"
    ))
}

/// O XWayland só é solicitado quando há um display X e o usuário o prefere.
fn prefer_x11_display(prefer_x11: bool) -> bool {
    prefer_x11
        && std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
        && !std::env::var("GT_WAYLAND").is_ok_and(|v| v == "1")
}

pub fn event_loop_hook(prefer_x11: bool) -> Option<eframe::EventLoopBuilderHook> {
    if !prefer_x11_display(prefer_x11) {
        return None;
    }
    Some(Box::new(|builder| {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }))
}

/// `true` quando a janela está rodando em X11/XWayland (posição pode ser salva/restaurada).
pub fn running_on_x11(prefer_x11: bool) -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty())
        || prefer_x11_display(prefer_x11)
}
