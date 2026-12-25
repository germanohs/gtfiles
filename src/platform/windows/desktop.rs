//! Abrir arquivos e terminal no Windows.
use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::i18n::Lang;
use crate::platform::tools::configure_background_command;
use crate::platform::types::InstalledApp;
use crate::platform::windows::fs_ops::to_wide_null;

/// Idioma do sistema: o da interface do Windows para este usuário.
pub fn system_language() -> Lang {
    // SAFETY: função sem argumentos. A língua fica nos 10 bits baixos (0x16 = português).
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x16 {
        Lang::Pt
    } else {
        Lang::En
    }
}

pub fn open_with_default_app(path: &Path) -> io::Result<()> {
    let verb = to_wide_null(OsStr::new("open"));
    let target = to_wide_null(path.as_os_str());
    // SAFETY: os textos terminam em NUL e vivem até o fim da chamada.
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (rc as isize) <= 32 {
        return Err(io::Error::other(tf!(
            "Falha ao abrir arquivo com o aplicativo padrão do Windows (código {}).",
            "Failed to open the file with the default Windows application (code {}).",
            rc as isize
        )));
    }
    Ok(())
}

pub fn open_with_system_dialog(path: &Path) -> io::Result<()> {
    let mut cmd = Command::new("rundll32.exe");
    cmd.arg("shell32.dll,OpenAs_RunDLL")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_background_command(&mut cmd);
    cmd.spawn()?;
    Ok(())
}

pub fn list_apps_for_file(_file_path: &Path) -> Vec<InstalledApp> {
    // On Windows we prefer the native Windows "Open With" dialog (`open_with_system_dialog`).
    Vec::new()
}

pub fn launch_app_with_file(_app: &InstalledApp, file_path: &Path) -> io::Result<()> {
    open_with_default_app(file_path)
}

/// Abre um terminal na pasta: o Windows Terminal, se estiver instalado; senão o PowerShell.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    launch_terminal(dir, None)
}

/// Como `open_terminal`, mas já executa `command` na pasta, com a saída aparecendo ao vivo.
/// Quando o comando termina, o terminal continua aberto na mesma pasta.
pub fn run_in_terminal(dir: &Path, command: &str) -> Result<(), String> {
    launch_terminal(dir, Some(command))
}

fn launch_terminal(dir: &Path, command: Option<&str>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let shell_args = |cmd: &mut Command| {
        cmd.arg("-NoExit");
        if let Some(command) = command {
            cmd.args(["-Command", command]);
        }
    };
    // Sem comando, o Windows Terminal abre o perfil padrão de quem usa.
    let mut terminal = Command::new("wt.exe");
    terminal.arg("-d").arg(dir);
    if command.is_some() {
        terminal.arg("powershell.exe");
        shell_args(&mut terminal);
    }
    if terminal.spawn().is_ok() {
        return Ok(());
    }
    let mut shell = Command::new("powershell.exe");
    shell_args(&mut shell);
    shell
        .current_dir(dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|err| {
            tf!(
                "Não foi possível abrir o terminal: {err}",
                "Could not open the terminal: {err}"
            )
        })
}
