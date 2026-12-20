use crate::core::file_snapshot::CopyConflictMode;
use crate::platform::files::{deletion_paths, transfer_paths};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub fn elevation_label() -> &'static str {
    "root / sudo"
}

/// No Linux a elevação roda o próprio comando pelo `pkexec`: o programa nunca é reaberto para
/// cumprir uma tarefa.
pub fn run_elevated_job_if_asked() -> Option<i32> {
    None
}

pub fn build_root_copy_args(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<Vec<OsString>, String> {
    transfer_args(sources, dest_dir, conflict_mode, false)
}

pub fn build_root_move_args(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<Vec<OsString>, String> {
    transfer_args(sources, dest_dir, conflict_mode, true)
}

/// Caminhos em argumentos próprios, sempre após o separador de opções.
fn transfer_args(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
    moving: bool,
) -> Result<Vec<OsString>, String> {
    let (paths, dest) = transfer_paths(sources, dest_dir, moving)?;
    let mut args: Vec<OsString> = if moving {
        vec!["mv".into()]
    } else {
        vec!["cp".into(), "-a".into()]
    };
    args.push(match conflict_mode {
        CopyConflictMode::Replace => "-f".into(),
        CopyConflictMode::Rename => "--backup=numbered".into(),
    });
    args.extend([
        "--target-directory".into(),
        dest.into_os_string(),
        "--".into(),
    ]);
    args.extend(paths.into_iter().map(PathBuf::into_os_string));
    Ok(args)
}

pub fn build_root_delete_args(paths: &[PathBuf]) -> Result<Vec<OsString>, String> {
    let mut args = vec!["rm".into(), "-rf".into(), "--".into()];
    args.extend(
        deletion_paths(paths)?
            .into_iter()
            .map(PathBuf::into_os_string),
    );
    Ok(args)
}

/// Executa `pkexec <args>` (sem shell), opcionalmente escrevendo `stdin` no processo.
pub(super) fn run_pkexec_output(
    args: &[OsString],
    stdin: Option<&[u8]>,
    op_label: &str,
) -> Result<Output, String> {
    let output = Command::new("pkexec")
        .args(args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            let sent = if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
                use std::io::Write;
                pipe.write_all(data)
            } else { Ok(()) };
            let out = child.wait_with_output()?;
            if out.status.success() {
                sent?;
            }
            Ok(out)
        })
        .map_err(|err| {
            tf!(
                "Não foi possível iniciar `pkexec` para {op_label}: {err}\nVerifique se o Polkit (`pkexec`) está instalado.", "Could not start `pkexec` to {op_label}: {err}\nCheck that Polkit (`pkexec`) is installed."
            )
        })?;

    if !output.status.success() {
        let lower = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
        if matches!(output.status.code(), Some(126 | 127))
            || lower.contains("dismissed")
            || lower.contains("not authorized")
        {
            return Err(t!(
                "Autenticação administrativa (root/sudo) cancelada pelo usuário.",
                "Administrative authentication (root/sudo) canceled by the user."
            )
            .to_string());
        }
    }
    Ok(output)
}

pub fn run_pkexec(args: &[OsString], stdin: Option<&[u8]>, op_label: &str) -> Result<(), String> {
    let output = run_pkexec_output(args, stdin, op_label)?;
    if output.status.success() {
        return Ok(());
    }
    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        tf!(
            "Falha ao executar {op_label} como root (código {code}).",
            "Failed to {op_label} as root (code {code})."
        )
    } else {
        tf!(
            "Falha ao executar {op_label} como root:\n{stderr}",
            "Failed to {op_label} as root:\n{stderr}"
        )
    })
}

pub fn run_root_copy(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<(), String> {
    let args = build_root_copy_args(sources, dest_dir, conflict_mode)?;
    run_pkexec(&args, None, t!("copiar arquivos", "copy files"))
}

pub fn run_root_delete(paths: &[PathBuf]) -> Result<(), String> {
    let args = build_root_delete_args(paths)?;
    run_pkexec(&args, None, t!("excluir arquivos", "delete files"))
}

pub fn run_root_move(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<(), String> {
    let args = build_root_move_args(sources, dest_dir, conflict_mode)?;
    run_pkexec(&args, None, t!("mover arquivos", "move files"))
}
