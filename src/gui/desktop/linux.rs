//! Integração com o desktop Linux: área de transferência de arquivos compatível com
//! Dolphin/Nautilus/Thunar, diálogos nativos (KDE `kdialog` / GNOME `zenity`),
//! registro do ícone + lançador `.desktop`, regra de janela do KWin e escolha X11/Wayland.
use super::{APP_ID, ClipboardFiles, DialogKind, DialogOutcome, DialogPurpose, ICON_128, KwinRule};
use crate::core::paths::{parse_uri_list, paths_to_uri_list};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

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
        let wayland = is_wayland();
        let read = |mime: &str| -> Option<String> {
            if wayland {
                wayland_read(mime)
                    .or_else(|| run_capture("wl-paste", &["--no-newline", "--type", mime]))
                    .or_else(|| {
                        run_capture("xclip", &["-o", "-selection", "clipboard", "-t", mime])
                    })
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
        let mut cut = false;
        let mut paths = Vec::new();
        if types
            .lines()
            .any(|t| t.trim() == "x-special/gnome-copied-files")
            && let Some(g) = read("x-special/gnome-copied-files")
        {
            cut = g.lines().next().is_some_and(|l| l.trim() == "cut");
            paths = parse_uri_list(&g);
        }
        if paths.is_empty() && types.lines().any(|t| t.trim() == "text/uri-list") {
            paths = read("text/uri-list")
                .map(|t| parse_uri_list(&t))
                .unwrap_or_default();
        }
        if !cut
            && types
                .lines()
                .any(|t| t.trim() == "application/x-kde-cutselection")
        {
            cut = read("application/x-kde-cutselection").is_some_and(|v| v.trim() == "1");
        }
        let _ = tx.send(ClipboardFiles {
            paths,
            cut,
            readable,
        });
    });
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
        let start_s = start.to_string_lossy().into_owned();
        let output = if has_command("kdialog") {
            let mut c = Command::new("kdialog");
            c.arg("--title").arg(&title);
            let action = match kind {
                DialogKind::Folder => "--getexistingdirectory",
                DialogKind::OpenFile => "--getopenfilename",
                DialogKind::SaveFile => "--getsavefilename",
            };
            c.arg(action).arg(&start_s);
            if matches!(purpose, DialogPurpose::DriveCredentials) {
                c.arg("*.json|Google OAuth (*.json)");
            }
            c.output().ok()
        } else if has_command("zenity") {
            let mut c = Command::new("zenity");
            c.arg("--file-selection").arg(format!("--title={title}"));
            match kind {
                DialogKind::SaveFile => {
                    c.arg("--save").arg("--confirm-overwrite");
                }
                DialogKind::Folder => {
                    c.arg("--directory");
                }
                DialogKind::OpenFile if matches!(purpose, DialogPurpose::DriveCredentials) => {
                    c.arg("--file-filter=Google OAuth | *.json");
                }
                DialogKind::OpenFile => {}
            }
            if kind == DialogKind::OpenFile {
                c.arg(format!("--filename={start_s}/"));
            } else {
                c.arg(format!("--filename={start_s}"));
            }
            c.output().ok()
        } else {
            let _ = tx.send(DialogOutcome::Unavailable(purpose, start));
            ctx.request_repaint();
            return;
        };
        let outcome = match output {
            Some(out) if out.status.success() => {
                // Só a quebra de linha final sai: espaços nas pontas e bytes fora do UTF-8
                // fazem parte do nome escolhido.
                use std::os::unix::ffi::OsStringExt;
                let mut bytes = out.stdout;
                while bytes.last().is_some_and(|b| matches!(b, b'\n' | b'\r')) {
                    bytes.pop();
                }
                if bytes.is_empty() {
                    DialogOutcome::Cancelled
                } else {
                    DialogOutcome::Picked(
                        purpose,
                        PathBuf::from(std::ffi::OsString::from_vec(bytes)),
                    )
                }
            }
            _ => DialogOutcome::Cancelled,
        };
        let _ = tx.send(outcome);
        ctx.request_repaint();
    });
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
        if let Ok(exe) = std::env::current_exe() {
            let s = exe.to_string_lossy();
            if s.contains("/deps/") || s.contains("/examples/") || s.contains("/debug/") {
                return;
            }
            let exec = if s.contains(' ') {
                format!("\"{}\"", s.replace('"', "\\\""))
            } else {
                s.into_owned()
            };
            let content = format!(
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
            );
            write_if_changed(
                &data_home
                    .join("applications")
                    .join(format!("{APP_ID}.desktop")),
                content.as_bytes(),
            );
        }
    });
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

fn kwinrules_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::platform::paths::home_dir().join(".config"))
        .join("kwinrulesrc")
}

/// Valor de `chave=` dentro de `[grupo]`, se existir.
fn kwin_value<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut current = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
        } else if current == group
            && let Some((k, v)) = line.split_once('=')
            && k == key
        {
            return Some(v);
        }
    }
    None
}

/// Lista de ids numa chave de `[General]`. O KWin 6.8 guarda a lista em `Order`; versões
/// anteriores usavam `rules` (com `count`), que o KWin novo migra para `Order` ao carregar.
fn kwin_rule_list(text: &str, key: &str) -> Vec<String> {
    kwin_value(text, "General", key)
        .map(|v| {
            v.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Id do grupo que guarda a regra do app, se houver.
fn kwin_rule_group(text: &str) -> Option<&str> {
    let wanted = format!("wmclass={APP_ID}");
    let mut group = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
        } else if line == wanted && group != "General" {
            return Some(group);
        }
    }
    None
}

/// Situação da regra do app num `kwinrulesrc` (texto do arquivo).
fn parse_kwin_rule(text: &str) -> KwinRule {
    match kwin_rule_group(text) {
        None => KwinRule::Missing,
        Some(id)
            if ["Order", "rules"]
                .iter()
                .any(|key| kwin_rule_list(text, key).iter().any(|r| r == id)) =>
        {
            KwinRule::Active
        }
        Some(id) => KwinRule::Unregistered(id.to_string()),
    }
}

/// Regra de janela do KWin (KDE Wayland) que lembra posição, tamanho e maximização do GT Files.
/// No Wayland o app não pode posicionar a própria janela; o compositor pode, com esta regra.
pub fn kwin_rule_state() -> KwinRule {
    std::fs::read_to_string(kwinrules_path())
        .map(|s| parse_kwin_rule(&s))
        .unwrap_or(KwinRule::Missing)
}

/// A sessão atual é o KDE Plasma? As regras de janela são do KWin.
pub fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case("KDE")))
        || std::env::var_os("KDE_FULL_SESSION").is_some()
}

/// Grava (ou conserta) a regra no `kwinrulesrc`, sem avisar o KWin. A regra cuida só da posição
/// e da maximização: o tamanho é guardado pelo próprio app, que o pede ao abrir a janela (no
/// Wayland vale o tamanho pedido pelo app, não o da regra).
fn write_kwin_rule(title_prefix: &str, x: i32, y: i32) -> Result<(), String> {
    if !has_command("kwriteconfig6") {
        return Err(t!(
            "O comando kwriteconfig6 (KDE Plasma 6) não foi encontrado.",
            "The kwriteconfig6 command (KDE Plasma 6) was not found."
        )
        .into());
    }
    let text = std::fs::read_to_string(kwinrules_path()).unwrap_or_default();
    let set = |group: &str, key: &str, val: &str| -> Result<(), String> {
        let ok = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kwinrulesrc",
                "--group",
                group,
                "--key",
                key,
                "--",
                val,
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(tf!(
                "Falha ao gravar “{key}” na regra do KWin.",
                "Failed to write “{key}” to the KWin rule."
            ))
        }
    };
    let id = match kwin_rule_group(&text) {
        Some(id) => id.to_string(),
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            set(
                &id,
                "Description",
                t!("GT Files — lembrar posição", "GT Files — remember position"),
            )?;
            set(&id, "wmclass", APP_ID)?;
            set(&id, "wmclassmatch", "1")?;
            set(&id, "wmclasscomplete", "false")?;
            set(&id, "types", "1")?;
            set(&id, "position", &format!("{x},{y}"))?;
            set(&id, "positionrule", "4")?;
            set(&id, "maximizehoriz", "false")?;
            set(&id, "maximizehorizrule", "4")?;
            set(&id, "maximizevert", "false")?;
            set(&id, "maximizevertrule", "4")?;
            id
        }
    };
    // Só a janela principal: as de Propriedades têm a mesma classe, mas outro título.
    if kwin_value(&text, &id, "titlematch").is_none() {
        set(&id, "title", title_prefix)?;
        set(&id, "titlematch", "2")?;
    }
    if parse_kwin_rule(&text) == KwinRule::Active {
        return Ok(());
    }
    // Registra o id sem perder as regras que já existem.
    let has_order = kwin_value(&text, "General", "Order").is_some();
    let has_rules = kwin_value(&text, "General", "rules").is_some();
    let mut order = kwin_rule_list(&text, "Order");
    order.push(id.clone());
    set("General", "Order", &order.join(","))?;
    if has_rules || !has_order {
        let mut rules = kwin_rule_list(&text, "rules");
        rules.push(id);
        set("General", "rules", &rules.join(","))?;
        set("General", "count", &rules.len().to_string())?;
    }
    Ok(())
}

/// Pede ao KWin para reler as regras. Devolve `false` se nenhum comando de D-Bus funcionou.
fn reload_kwin() -> bool {
    let tries: [(&str, &[&str]); 3] = [
        ("qdbus6", &["org.kde.KWin", "/KWin", "reconfigure"]),
        (
            "busctl",
            &[
                "--user",
                "call",
                "org.kde.KWin",
                "/KWin",
                "org.kde.KWin",
                "reconfigure",
            ],
        ),
        (
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                "/KWin",
                "--method",
                "org.kde.KWin.reconfigure",
            ],
        ),
    ];
    tries.iter().any(|(cmd, args)| {
        has_command(cmd)
            && Command::new(cmd)
                .args(*args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
    })
}

/// Cria (ou conserta) a regra e avisa o KWin. `Ok(false)` = regra gravada, mas o KWin não pôde
/// ser avisado (vale a partir da próxima sessão).
pub fn create_kwin_rule(title_prefix: &str, x: i32, y: i32) -> Result<bool, String> {
    if !is_kde() {
        return Err(t!(
            "Esta opção usa as regras de janela do KDE Plasma, e a sessão atual não é KDE.",
            "This option uses KDE Plasma window rules, and the current session is not KDE."
        )
        .into());
    }
    write_kwin_rule(title_prefix, x, y)?;
    if kwin_rule_state() != KwinRule::Active {
        return Err(tf!(
            "A regra foi gravada, mas não aparece como ativa em {}.",
            "The rule was written, but it does not show as active in {}.",
            kwinrules_path().display()
        ));
    }
    Ok(reload_kwin())
}

#[cfg(test)]
mod kwin_tests {
    use super::*;

    const GROUP: &str =
        "[3c9c]\nDescription=GT Files\nposition=263,203\nwmclass=br.gt.Files\nwmclassmatch=1\n";

    #[test]
    fn regra_listada_em_order_e_ativa() {
        // Formato do KWin 6.8: a lista de regras fica em `[General] Order`.
        let text = format!("{GROUP}\n[General]\nOrder=aaaa,3c9c\n");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
    }

    #[test]
    fn regra_listada_em_rules_e_ativa() {
        let text = format!("{GROUP}\n[General]\ncount=2\nrules=aaaa,3c9c\n");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
    }

    #[test]
    fn regra_fora_das_listas_nao_e_ativa() {
        let text = format!("{GROUP}\n[General]\nOrder=aaaa\n");
        assert_eq!(
            parse_kwin_rule(&text),
            KwinRule::Unregistered("3c9c".into())
        );
        assert_eq!(
            parse_kwin_rule(GROUP),
            KwinRule::Unregistered("3c9c".into())
        );
    }

    #[test]
    fn sem_regra_do_app() {
        assert_eq!(
            parse_kwin_rule("[General]\nOrder=aaaa\n\n[aaaa]\nwmclass=dolphin\n"),
            KwinRule::Missing
        );
        assert_eq!(parse_kwin_rule(""), KwinRule::Missing);
    }

    #[test]
    fn le_valor_so_do_grupo_pedido() {
        let text = "[a]\ntitlematch=2\n\n[b]\nwmclass=x\n";
        assert_eq!(kwin_value(text, "a", "titlematch"), Some("2"));
        assert_eq!(kwin_value(text, "b", "titlematch"), None);
    }

    /// Grava de verdade com o kwriteconfig6, numa pasta de configuração temporária. Fica fora
    /// da execução normal porque troca `XDG_CONFIG_HOME` do processo:
    /// `cargo test -- --ignored grava_regra --test-threads=1`.
    #[test]
    #[ignore]
    fn grava_regra_em_pasta_temporaria() {
        let dir = std::env::temp_dir().join(format!("gt-kwin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kwinrulesrc");
        // SAFETY: teste isolado, executado sozinho (`--test-threads=1`).
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };

        // Regra ativa de outra versão, sem o filtro de título: só ganha o filtro.
        std::fs::write(&file, format!("{GROUP}\n[General]\nOrder=aaaa,3c9c\n")).unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        println!("{text}");
        assert_eq!(kwin_value(&text, "3c9c", "titlematch"), Some("2"));
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
        assert!(kwin_value(&text, "General", "rules").is_none());

        // Grupo fora da lista: entra em `Order` sem tirar a regra que já estava lá.
        std::fs::write(&file, format!("{GROUP}\n[General]\nOrder=aaaa\n")).unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            vec!["aaaa".to_string(), "3c9c".to_string()]
        );
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);

        // Arquivo vazio: cria a regra (sem tamanho) e a registra nos dois formatos.
        std::fs::write(&file, "").unwrap();
        write_kwin_rule("GT Files ·", 10, 20).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        println!("{text}");
        assert_eq!(parse_kwin_rule(&text), KwinRule::Active);
        assert!(text.contains("position=10,20") && !text.contains("size="));
        assert_eq!(
            kwin_rule_list(&text, "Order"),
            kwin_rule_list(&text, "rules")
        );
        assert_eq!(kwin_value(&text, "General", "count"), Some("1"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
