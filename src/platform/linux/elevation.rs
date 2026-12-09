use crate::core::file_snapshot::CopyConflictMode;
use crate::core::paths::normalize_lexical;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn elevation_label() -> &'static str {
    "root / sudo"
}

/// No Linux a elevação roda o próprio comando pelo `pkexec`: o programa nunca é reaberto para
/// cumprir uma tarefa.
pub fn run_elevated_job_if_asked() -> Option<i32> {
    None
}

/// Builds safe argv for `pkexec cp` (never passes through a shell, always separates paths with `--`).
pub fn build_root_copy_args(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<Vec<OsString>, String> {
    if sources.is_empty() {
        return Err(t!("Nenhum arquivo ou pasta selecionado para copiar.", "No file or folder selected to copy.").to_string());
    }
    let norm_dest = normalize_lexical(dest_dir);
    if !norm_dest.is_dir() {
        return Err(tf!(
            "Pasta de destino inválida ou inexistente: {}", "Invalid or missing destination folder: {}",
            norm_dest.display()
        ));
    }
    let mut args: Vec<OsString> = vec!["cp".into(), "-a".into()];
    match conflict_mode {
        CopyConflictMode::Replace => args.push("-f".into()),
        CopyConflictMode::Rename => args.push("--backup=numbered".into()),
    }
    args.push("--target-directory".into());
    args.push(norm_dest.as_os_str().to_os_string());
    args.push("--".into());
    for src in sources {
        let norm_src = normalize_lexical(src);
        if norm_src == norm_dest {
            return Err(t!("A origem e o destino são o mesmo diretório.", "The source and the destination are the same directory.").to_string());
        }
        args.push(norm_src.into_os_string());
    }
    Ok(args)
}

/// Builds safe argv for `pkexec rm -rf -- <paths>` and blocks deleting `/`.
pub fn build_root_delete_args(paths: &[PathBuf]) -> Result<Vec<OsString>, String> {
    if paths.is_empty() {
        return Err(t!("Nenhum item selecionado para excluir.", "No item selected to delete.").to_string());
    }
    let mut args: Vec<OsString> = vec!["rm".into(), "-rf".into(), "--".into()];
    for p in paths {
        let norm = normalize_lexical(p);
        if norm.as_os_str().is_empty() || norm == Path::new("/") {
            return Err(
                t!("Operação bloqueada: não é permitido excluir a raiz do sistema (/).", "Operation blocked: deleting the system root (/) is not allowed.").to_string(),
            );
        }
        args.push(norm.into_os_string());
    }
    Ok(args)
}

fn run_pkexec_command(args: &[OsString], op_label: &str) -> Result<(), String> {
    run_pkexec(args, None, op_label)
}

/// Executa `pkexec <args>` (sem shell), opcionalmente escrevendo `stdin` no processo.
pub fn run_pkexec(args: &[OsString], stdin: Option<&[u8]>, op_label: &str) -> Result<(), String> {
    let output = Command::new("pkexec")
        .args(args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
                use std::io::Write;
                pipe.write_all(data)?;
            }
            child.wait_with_output()
        })
        .map_err(|err| {
            tf!(
                "Não foi possível iniciar `pkexec` para {op_label}: {err}\nVerifique se o Polkit (`pkexec`) está instalado.", "Could not start `pkexec` to {op_label}: {err}\nCheck that Polkit (`pkexec`) is installed."
            )
        })?;

    if output.status.success() {
        return Ok(());
    }

    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let lower = stderr.to_ascii_lowercase();
    if code == 126 || code == 127 || lower.contains("dismissed") || lower.contains("not authorized")
    {
        return Err(t!("Autenticação administrativa (root/sudo) cancelada pelo usuário.", "Administrative authentication (root/sudo) canceled by the user.").to_string());
    }
    Err(if stderr.is_empty() {
        tf!("Falha ao executar {op_label} como root (código {code}).", "Failed to {op_label} as root (code {code}).")
    } else {
        tf!("Falha ao executar {op_label} como root:\n{stderr}", "Failed to {op_label} as root:\n{stderr}")
    })
}

pub fn run_root_copy(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<(), String> {
    let args = build_root_copy_args(sources, dest_dir, conflict_mode)?;
    run_pkexec_command(&args, t!("copiar arquivos", "copy files"))
}

pub fn run_root_delete(paths: &[PathBuf]) -> Result<(), String> {
    let args = build_root_delete_args(paths)?;
    run_pkexec_command(&args, t!("excluir arquivos", "delete files"))
}

/// Builds safe argv for `pkexec mv` (sem shell, caminhos após `--`), bloqueando mover uma pasta
/// para dentro dela mesma e mover a raiz `/`.
pub fn build_root_move_args(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<Vec<OsString>, String> {
    if sources.is_empty() {
        return Err(t!("Nenhum arquivo ou pasta selecionado para mover.", "No file or folder selected to move.").to_string());
    }
    let norm_dest = normalize_lexical(dest_dir);
    if !norm_dest.is_dir() {
        return Err(tf!(
            "Pasta de destino inválida ou inexistente: {}", "Invalid or missing destination folder: {}",
            norm_dest.display()
        ));
    }
    let mut args: Vec<OsString> = vec!["mv".into()];
    match conflict_mode {
        CopyConflictMode::Replace => args.push("-f".into()),
        CopyConflictMode::Rename => args.push("--backup=numbered".into()),
    }
    args.push("--target-directory".into());
    args.push(norm_dest.as_os_str().to_os_string());
    args.push("--".into());
    for src in sources {
        let norm_src = normalize_lexical(src);
        if norm_src.as_os_str().is_empty() || norm_src == Path::new("/") {
            return Err(t!("Operação bloqueada: não é permitido mover a raiz do sistema (/).", "Operation blocked: moving the system root (/) is not allowed.").to_string());
        }
        if norm_dest.starts_with(&norm_src) {
            return Err(t!("O destino não pode ser a própria origem nem uma subpasta dela.", "The destination cannot be the source itself or one of its subfolders.").to_string());
        }
        if norm_src.parent() == Some(norm_dest.as_path()) {
            return Err(tf!(
                "{} já está na pasta de destino.", "{} is already in the destination folder.",
                norm_src.display()
            ));
        }
        args.push(norm_src.into_os_string());
    }
    Ok(args)
}

pub fn run_root_move(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<(), String> {
    let args = build_root_move_args(sources, dest_dir, conflict_mode)?;
    run_pkexec_command(&args, t!("mover arquivos", "move files"))
}
