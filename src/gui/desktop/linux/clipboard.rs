//! Área de transferência de arquivos compatível com Dolphin, Nautilus e Thunar.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::run_capture;
use crate::core::paths::{parse_uri_list, paths_to_uri_list};
use crate::gui::desktop::ClipboardFiles;
use crate::platform::tools::has_command;

fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// Publica os caminhos na área de transferência do sistema.
///
/// No Wayland, via protocolo nativo (wl-clipboard-rs) oferecendo AO MESMO TEMPO:
/// `text/uri-list`, `x-special/gnome-copied-files` ("copy"/"cut" — Nautilus/Thunar),
/// `application/x-kde-cutselection` ("1" ao recortar — Dolphin) e texto puro com os caminhos.
/// Assim "Recortar" no GT Files + "Colar" no Dolphin/Nautilus MOVE. Sem Wayland: `xclip`/`wl-copy`.
/// Retorna `false` se nenhum caminho funcionou.
pub fn clipboard_copy_paths(paths: &[PathBuf], cut: bool) -> bool {
    let uris = paths_to_uri_list(paths);
    if is_wayland() && wayland_copy_multi(paths, &uris, cut) {
        return true;
    }
    // Estas ferramentas oferecem um só tipo. Só o formato do GNOME leva o "cut": com a lista
    // de URIs pura, colar um recorte (aqui, no Nautilus ou no Thunar) copiaria em vez de mover.
    let (mime, data) = if cut {
        (
            "x-special/gnome-copied-files",
            gnome_copied_files(&uris, true),
        )
    } else {
        ("text/uri-list", uris.clone())
    };
    let attempts: Vec<(&str, Vec<&str>)> = vec![
        ("xclip", vec!["-selection", "clipboard", "-t", mime, "-i"]),
        ("wl-copy", vec!["--type", mime]),
    ];
    for (cmd, args) in attempts {
        if !has_command(cmd) {
            continue;
        }
        if let Ok(mut child) = Command::new(cmd)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take()
                && stdin.write_all(data.as_bytes()).is_err()
            {
                drop(stdin);
                let _ = child.wait();
                continue;
            }
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return true;
        }
    }
    false
}

/// `x-special/gnome-copied-files`: "cut" ou "copy" e um URI por linha.
fn gnome_copied_files(uris: &str, cut: bool) -> String {
    let uri_lines: Vec<&str> = uris
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    format!(
        "{}\n{}",
        if cut { "cut" } else { "copy" },
        uri_lines.join("\n")
    )
}

fn wayland_copy_multi(paths: &[PathBuf], uris: &str, cut: bool) -> bool {
    use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
    let bytes = |s: &str| Source::Bytes(s.as_bytes().to_vec().into_boxed_slice());
    let gnome = gnome_copied_files(uris, cut);
    let plain = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let mut sources = vec![
        MimeSource {
            source: bytes(uris),
            mime_type: MimeType::Specific("text/uri-list".into()),
        },
        MimeSource {
            source: bytes(&gnome),
            mime_type: MimeType::Specific("x-special/gnome-copied-files".into()),
        },
        MimeSource {
            source: bytes(&plain),
            mime_type: MimeType::Specific("text/plain;charset=utf-8".into()),
        },
        MimeSource {
            source: bytes(&plain),
            mime_type: MimeType::Specific("text/plain".into()),
        },
        MimeSource {
            source: bytes(&plain),
            mime_type: MimeType::Specific("UTF8_STRING".into()),
        },
    ];
    if cut {
        sources.push(MimeSource {
            source: bytes("1"),
            mime_type: MimeType::Specific("application/x-kde-cutselection".into()),
        });
    }
    // Serve em uma thread própria enquanto o GT Files for o dono da área de transferência.
    Options::new().copy_multi(sources).is_ok()
}

/// Lista os tipos oferecidos na área de transferência pelo protocolo nativo do Wayland
/// (não depende do `wl-paste` instalado). Área vazia conta como lida, sem tipos.
fn wayland_types() -> Option<String> {
    use wl_clipboard_rs::paste::{ClipboardType, Error, Seat, get_mime_types};
    match get_mime_types(ClipboardType::Regular, Seat::Unspecified) {
        Ok(types) => Some(types.into_iter().collect::<Vec<_>>().join("\n")),
        Err(Error::ClipboardEmpty) => Some(String::new()),
        Err(_) => None,
    }
}

fn wayland_read(mime: &str) -> Option<String> {
    use std::io::Read;
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};
    let (mut pipe, _) = get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        MimeType::Specific(mime),
    )
    .ok()?;
    let mut buf = Vec::new();
    pipe.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Lê arquivos da área de transferência (no Wayland pelo protocolo nativo; `wl-paste`/`xclip`
/// ficam como reserva): só `text/uri-list` (texto comum, como um caminho
/// copiado com "Copiar caminho", nunca vira cópia de arquivo por engano). Detecta "Recortar"
/// do KDE (`application/x-kde-cutselection`) e do GNOME (`x-special/gnome-copied-files`).
pub fn clipboard_read_files() -> ClipboardFiles {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read_offered_files());
    });
    // Quem oferece os dados pode não responder: a interface não espera por ele.
    let mut res = rx
        .recv_timeout(Duration::from_millis(1500))
        .unwrap_or(ClipboardFiles {
            paths: Vec::new(),
            cut: false,
            readable: false,
        });
    res.paths.retain(|p| p.exists());
    res
}

fn read_offered_files() -> ClipboardFiles {
    let wayland = is_wayland();
    let read = |mime: &str| -> Option<String> {
        if wayland {
            wayland_read(mime)
                .or_else(|| run_capture("wl-paste", &["--no-newline", "--type", mime]))
                .or_else(|| run_capture("xclip", &["-o", "-selection", "clipboard", "-t", mime]))
        } else {
            run_capture("xclip", &["-o", "-selection", "clipboard", "-t", mime])
                .or_else(|| run_capture("wl-paste", &["--no-newline", "--type", mime]))
        }
    };
    let types = if wayland {
        wayland_types().or_else(|| run_capture("wl-paste", &["--list-types"]))
    } else {
        run_capture("xclip", &["-o", "-selection", "clipboard", "-t", "TARGETS"])
    };
    let readable = types.is_some();
    let types = types.unwrap_or_default();
    let offers = |mime: &str| types.lines().any(|t| t.trim() == mime);
    let mut cut = false;
    let mut paths = Vec::new();
    if offers("x-special/gnome-copied-files")
        && let Some(g) = read("x-special/gnome-copied-files")
    {
        cut = g.lines().next().is_some_and(|l| l.trim() == "cut");
        paths = parse_uri_list(&g);
    }
    if paths.is_empty() && offers("text/uri-list") {
        paths = read("text/uri-list")
            .map(|t| parse_uri_list(&t))
            .unwrap_or_default();
    }
    if !cut && offers("application/x-kde-cutselection") {
        cut = read("application/x-kde-cutselection").is_some_and(|v| v.trim() == "1");
    }
    ClipboardFiles {
        paths,
        cut,
        readable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Precisa de uma sessão Wayland viva e substitui a área de transferência: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn copia_e_le_arquivos_pelo_wayland_nativo() {
        let paths = vec![std::env::current_exe().unwrap()];
        assert!(clipboard_copy_paths(&paths, true));
        std::thread::sleep(Duration::from_millis(300));
        let got = clipboard_read_files();
        assert!(got.readable);
        assert_eq!(got.paths, paths);
        assert!(got.cut);
    }
}
