//! Integração com o desktop Linux: diálogos nativos (KDE `kdialog` / GNOME `zenity`), registro
//! do ícone e do lançador `.desktop`, área de transferência e regra de janela do KWin.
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
    waker: kit_rune::rune::Waker,
    title: String,
    start: PathBuf,
    purpose: DialogPurpose,
    kind: DialogKind,
) {
    std::thread::spawn(move || {
        let outcome = match dialog_command(&title, &start, kind) {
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
        waker();
    });
}

/// `None` quando o sistema não tem `kdialog` nem `zenity`.
fn dialog_command(title: &str, start: &Path, kind: DialogKind) -> Option<Command> {
    let start = start.to_string_lossy();
    if has_command("kdialog") {
        let mut c = Command::new("kdialog");
        c.arg("--title").arg(title);
        let action = match kind {
            DialogKind::Folder => "--getexistingdirectory",
            DialogKind::SaveFile => "--getsavefilename",
        };
        c.arg(action).arg(&*start);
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
    }
    c.arg(format!("--filename={start}"));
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

/// A entrada manual e a automática compartilham o mesmo modelo de menu.
fn desktop_entry(exe: &str) -> Option<String> {
    if exe.contains("/deps/")
        || exe.contains("/examples/")
        || exe.contains("/debug/")
        || exe.contains(['\n', '\r'])
    {
        return None;
    }
    // Escapar primeiro o argumento de Exec e depois as barras da chave .desktop.
    let exec = if exe
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b))
    {
        exe.to_owned()
    } else {
        let mut arg = String::from("\"");
        for c in exe.chars() {
            match c {
                '\\' | '"' | '$' | '\x60' => arg.push('\\'),
                '%' => arg.push('%'),
                _ => {}
            }
            arg.push(c);
        }
        arg.push('"');
        arg.replace('\\', "\\\\")
    };
    // O GIO verifica o primeiro executável antes de expandir %% para %.
    let exec = if exe.contains('%') {
        format!("/usr/bin/env -- {exec}")
    } else {
        exec
    };
    let template = include_str!("../../../assets/br.gt.Files.desktop");
    Some(template.replacen("Exec=GTFiles ", &format!("Exec={exec} "), 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_opens_folders_and_keeps_the_app_id() {
        let entry = desktop_entry("/opt/GTFiles").unwrap();
        for line in [
            "Exec=/opt/GTFiles %U",
            "MimeType=inode/directory;",
            "Icon=br.gt.Files",
            "StartupWMClass=br.gt.Files",
        ] {
            assert!(entry.lines().any(|s| s == line), "{line}");
        }
        assert_eq!(entry.lines().filter(|s| s.starts_with("Exec=")).count(), 1);
        assert!(desktop_entry("/opt/debug/GTFiles").is_none());
        assert!(desktop_entry("/opt/a\nExec=outro").is_none());
    }

    #[test]
    fn desktop_entry_quotes_a_single_path_and_preserves_the_url_argument() {
        let entry = desktop_entry("/opt/Meus arquivos & 100%/GTFiles").unwrap();
        assert!(entry.contains("Exec=/usr/bin/env -- \"/opt/Meus arquivos & 100%%/GTFiles\" %U\n"));
        assert!(
            desktop_entry("/opt/$a/GTFiles")
                .unwrap()
                .contains(r#"Exec="/opt/\\$a/GTFiles" %U"#)
        );
    }
}
