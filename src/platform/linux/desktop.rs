use crate::i18n::{from_locale, Lang};
use crate::platform::types::{InstalledApp, MountedVolume};
use crate::core::paths::unescape_mount_path;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Idioma do sistema: vale a primeira variável definida, na ordem do gettext: `LANGUAGE` (lista
/// separada por `:`), `LC_ALL`, `LC_MESSAGES` e `LANG`.
pub fn system_language() -> Lang {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .map_or(Lang::En, |value| from_locale(value.split(':').next().unwrap_or("")))
}

pub fn list_mounted_volumes() -> Vec<MountedVolume> {
    const IGNORED_FS: &[&str] = &[
        "proc",
        "sysfs",
        "devtmpfs",
        "devpts",
        "tmpfs",
        "cgroup",
        "cgroup2",
        "pstore",
        "efivarfs",
        "bpf",
        "autofs",
        "mqueue",
        "hugetlbfs",
        "debugfs",
        "tracefs",
        "securityfs",
        "configfs",
        "fusectl",
        "ramfs",
        "overlay",
        "squashfs",
        "rpc_pipefs",
        "binfmt_misc",
        "nsfs",
        "fuse.portal",
        "fuse.gvfsd-fuse",
    ];

    let mut volumes = Vec::new();
    let mut seen = HashSet::new();

    volumes.push(MountedVolume {
        name: t!("Sistema de arquivos (/)", "File system (/)").to_string(),
        mount_point: PathBuf::from("/"),
        fs_type: "root".to_string(),
    });
    seen.insert(PathBuf::from("/"));

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 {
                continue;
            }
            let mount_point_raw = unescape_mount_path(parts[1]);
            let fs_type = parts[2];
            if IGNORED_FS.contains(&fs_type) {
                continue;
            }
            if mount_point_raw.starts_with("/proc")
                || mount_point_raw.starts_with("/sys")
                || mount_point_raw.starts_with("/dev")
                || mount_point_raw.starts_with("/snap")
                || mount_point_raw == "/boot"
                || mount_point_raw == "/boot/efi"
            {
                continue;
            }
            let mp = PathBuf::from(&mount_point_raw);
            if !seen.insert(mp.clone()) || !mp.is_dir() {
                continue;
            }
            let label = mp
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| mount_point_raw.clone());
            volumes.push(MountedVolume {
                name: format!("{label} ({fs_type})"),
                mount_point: mp,
                fs_type: fs_type.to_string(),
            });
        }
    }
    volumes
}

/// Returns `true` when `path` is an executable native ELF binary or shebang script (not a shared library).
pub(crate) fn is_native_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
        return false;
    }

    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.ends_with(".so") || name.contains(".so."))
    {
        return false;
    }

    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    let mut read_len = 0;
    while read_len < magic.len() {
        match file.read(&mut magic[read_len..]) {
            Ok(0) => break,
            Ok(n) => read_len += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    let header = &magic[..read_len];
    header.starts_with(b"\x7fELF") || header.starts_with(b"#!")
}

/// Opens a file directly when it is a native executable, or via the Linux desktop handler otherwise.
pub fn open_with_default_app(path: &Path) -> io::Result<()> {
    if is_native_executable(path) {
        let mut cmd = Command::new(path);
        if let Some(parent) = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
        {
            cmd.current_dir(parent);
        }
        return spawn_in_own_scope(&mut cmd);
    }

    if spawn_in_own_scope(Command::new("xdg-open").arg(path)).is_ok() {
        return Ok(());
    }
    spawn_in_own_scope(Command::new("gio").arg("open").arg(path))
}

/// Starts a program in its own systemd scope, as Dolphin/KDE do, so the system monitor lists it
/// under its own name and stopping GT Files' group does not take it down (e.g. a VM opened from
/// here). Falls back to a plain child process when there is no user systemd or the program is
/// not found (a missing program must still fail here, for the callers' fallback chains).
fn spawn_in_own_scope(cmd: &mut Command) -> io::Result<()> {
    let program = Path::new(cmd.get_program());
    let found = if program.components().count() > 1 {
        program.is_file()
    } else {
        std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
    };
    let systemd = std::env::var_os("XDG_RUNTIME_DIR")
        .is_some_and(|d| Path::new(&d).join("systemd/private").exists());
    if found && systemd {
        let mut scoped = Command::new("systemd-run");
        scoped
            .args(["--user", "--scope", "--quiet", "--collect", "--"])
            .arg(cmd.get_program())
            .args(cmd.get_args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dir) = cmd.get_current_dir() {
            scoped.current_dir(dir);
        }
        if scoped.spawn().is_ok() {
            return Ok(());
        }
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}

/// Opens the native OS "Open With" dialog when supported (on Linux UI frontends show their own list
/// using `list_apps_for_file`, or fall back to KDE/desktop tools).
pub fn open_with_system_dialog(path: &Path) -> io::Result<()> {
    // Fallback for non-GTK UIs if invoked directly: open default app.
    open_with_default_app(path)
}

/// Lists desktop `.desktop` applications available on Linux (UI-agnostic Open With).
pub fn list_apps_for_file(_file_path: &Path) -> Vec<InstalledApp> {
    let mut dirs = vec![
        crate::platform::linux::paths::xdg_data_home().join("applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ];
    if let Ok(xdg_dirs) = std::env::var("XDG_DATA_DIRS") {
        for d in xdg_dirs.split(':').filter(|s| !s.is_empty()) {
            let p = PathBuf::from(d).join("applications");
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }

    let mut seen_ids = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some(app) = parse_desktop_entry(&id, &content) {
                apps.push(app);
            }
        }
    }
    apps.sort_by(|a, b| crate::core::models::compare_ci(&a.name, &b.name));
    apps
}

fn parse_desktop_entry(id: &str, content: &str) -> Option<InstalledApp> {
    let mut in_entry = false;
    let mut name = None;
    let mut desc = None;
    let mut exec = None;
    let mut app_type = None;
    let mut no_display = false;
    let mut hidden = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry || trimmed.starts_with('#') || trimmed.is_empty() {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        match k {
            "Type" => app_type = Some(v),
            "Name" if name.is_none() => name = Some(v.to_string()),
            "Comment" if desc.is_none() => desc = Some(v.to_string()),
            "Exec" if exec.is_none() => exec = Some(v.to_string()),
            "NoDisplay" => no_display = v.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if app_type != Some("Application") || no_display || hidden {
        return None;
    }
    Some(InstalledApp {
        id: id.to_string(),
        name: name?,
        description: desc,
        exec: exec?,
    })
}

pub fn launch_app_with_file(app: &InstalledApp, file_path: &Path) -> io::Result<()> {
    if spawn_in_own_scope(Command::new("gtk-launch").arg(&app.id).arg(file_path)).is_ok() {
        return Ok(());
    }
    if spawn_in_own_scope(
        Command::new("gio")
            .arg("launch")
            .arg(Path::new("/usr/share/applications").join(&app.id))
            .arg(file_path),
    )
    .is_ok()
    {
        return Ok(());
    }
    let cmd_bin = app.exec.split_whitespace().next().unwrap_or("");
    if cmd_bin.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            t!("Executável não definido para este aplicativo.", "No executable defined for this application."),
        ));
    }
    spawn_in_own_scope(Command::new(cmd_bin).arg(file_path))
}

/// On pure X11 sessions (not Wayland), queries the active window's `(x, y)` coordinates via `xdotool`.
pub fn query_window_position() -> Option<(i32, i32)> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_none() {
        return None;
    }
    let output = Command::new("xdotool")
        .args(["getactivewindow", "getwindowgeometry", "--shell"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut x = None;
    let mut y = None;
    for line in stdout.lines() {
        if let Some(val) = line.strip_prefix("X=") {
            x = val.trim().parse::<i32>().ok();
        } else if let Some(val) = line.strip_prefix("Y=") {
            y = val.trim().parse::<i32>().ok();
        }
    }
    x.zip(y)
}

/// On pure X11 sessions (not Wayland), restores the active window's `(x, y)` coordinates via `xdotool`.
pub fn restore_window_position(x: i32, y: i32) {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_none() {
        return;
    }
    let _ = Command::new("xdotool")
        .args(["getactivewindow", "windowmove", &x.to_string(), &y.to_string()])
        .output();
}

/// Abre o terminal padrão do desktop na pasta. Ordem: `$TERMINAL`, o terminal escolhido no KDE
/// (`TerminalApplication` em kdeglobals), `xdg-terminal-exec`, e depois os mais comuns
/// (Konsole primeiro). `Err` com o que fazer, se nenhum abriu.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    launch_terminal(dir, None)
}

/// Como `open_terminal`, mas já executa `command` na pasta, com a saída aparecendo ao vivo.
/// Quando o comando termina, o terminal continua aberto num shell na mesma pasta.
pub fn run_in_terminal(dir: &Path, command: &str) -> Result<(), String> {
    launch_terminal(dir, Some(command))
}

fn launch_terminal(dir: &Path, command: Option<&str>) -> Result<(), String> {
    // O comando roda no shell do usuário (PATH do cargo etc.) e, ao terminar, o shell fica aberto.
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "sh".to_string());
    let script = command.map(|c| format!("{c}; exec {shell}"));
    // Argumentos por terminal: como passar a pasta e como passar um comando a executar.
    let flags = |bin: &str| -> (Option<&'static [&'static str]>, &'static [&'static str]) {
        let name = Path::new(bin).file_name().and_then(|n| n.to_str()).unwrap_or("");
        match name {
            "konsole" => (Some(&["--workdir"]), &["-e"]),
            "gnome-terminal" | "ptyxis" => (Some(&["--working-directory"]), &["--"]),
            "kgx" | "alacritty" | "tilix" => (Some(&["--working-directory"]), &["-e"]),
            "xfce4-terminal" | "terminator" => (Some(&["--working-directory"]), &["-x"]),
            "foot" => (Some(&["--working-directory"]), &[]),
            "kitty" => (Some(&["--directory"]), &[]),
            "wezterm" => (Some(&["start", "--cwd"]), &["--"]),
            "xdg-terminal-exec" => (None, &[]),
            _ => (None, &["-e"]),
        }
    };
    let spawn = |cmd: &str| -> bool {
        let mut parts = cmd.split_whitespace();
        let Some(bin) = parts.next() else { return false };
        let (dir_flag, exec_flag) = flags(bin);
        let mut c = Command::new(bin);
        c.args(parts);
        if let Some(flag) = dir_flag {
            c.args(flag).arg(dir);
        }
        if let Some(script) = &script {
            c.args(exec_flag).arg(&shell).arg("-c").arg(script);
        }
        // Os outros terminais herdam a pasta atual do processo.
        c.current_dir(dir);
        spawn_in_own_scope(&mut c).is_ok()
    };
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(t) = std::env::var("TERMINAL") {
        candidates.push(t);
    }
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(text) = std::fs::read_to_string(Path::new(&home).join(".config/kdeglobals"))
        && let Some(v) = text.lines().find_map(|l| l.trim().strip_prefix("TerminalApplication="))
    {
        candidates.push(v.trim().to_string());
    }
    for bin in [
        "xdg-terminal-exec", "konsole", "gnome-terminal", "kgx", "ptyxis", "kitty", "alacritty", "wezterm", "foot",
        "xfce4-terminal", "tilix", "terminator", "xterm",
    ] {
        candidates.push(bin.to_string());
    }
    if candidates.iter().any(|cmd| spawn(cmd)) {
        return Ok(());
    }
    Err(t!("Nenhum terminal encontrado (instale o Konsole ou defina $TERMINAL).", "No terminal found (install Konsole or set $TERMINAL).").to_string())
}

#[cfg(test)]
mod tests {
    use super::{is_native_executable, spawn_in_own_scope};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_with_mode(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn detects_native_executables_and_ignores_non_executables() {
        let dir = std::env::temp_dir().join(format!("gt_desktop_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let _guard = TempDirGuard(dir.clone());

        let elf_exec = write_with_mode(&dir, "app_bin", b"\x7fELF\x02\x01\x01\x00", 0o755);
        let elf_non_exec = write_with_mode(&dir, "app_no_x", b"\x7fELF\x02\x01\x01\x00", 0o644);
        let shared_lib = write_with_mode(&dir, "libsample.so", b"\x7fELF\x02\x01\x01\x00", 0o755);
        let versioned_so =
            write_with_mode(&dir, "libsample.so.1.2", b"\x7fELF\x02\x01\x01\x00", 0o755);
        let script_exec = write_with_mode(&dir, "run.sh", b"#!/bin/sh\necho ok\n", 0o755);
        let data_with_x = write_with_mode(&dir, "doc.pdf", b"%PDF-1.7\n", 0o777);

        assert!(!is_native_executable(&dir));
        assert!(is_native_executable(&elf_exec));
        assert!(!is_native_executable(&elf_non_exec));
        assert!(!is_native_executable(&shared_lib));
        assert!(!is_native_executable(&versioned_so));
        assert!(is_native_executable(&script_exec));
        assert!(!is_native_executable(&data_with_x));
    }

    #[test]
    fn own_scope_spawn_fails_for_missing_program() {
        // The terminal and "open with" fallback chains depend on this error.
        assert!(spawn_in_own_scope(&mut std::process::Command::new("gt-no-such-program-xyz")).is_err());
    }
}
