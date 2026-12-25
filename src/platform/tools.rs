//! Programas externos: 7-Zip, pdftotext e rclone.
use std::env;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::core::operation_progress::CancelToken;
use crate::platform::types::PdfExtractError;

/// Alocador usado pelo executável (ver main.rs).
pub fn allocator_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "jemalloc"
    }
    #[cfg(target_os = "macos")]
    {
        t!("o do macOS", "macOS system allocator")
    }
    #[cfg(windows)]
    {
        t!("o do Windows", "Windows heap")
    }
}

#[cfg(unix)]
pub fn configure_background_command(_cmd: &mut Command) {}

#[cfg(windows)]
pub fn configure_background_command(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(target_os = "linux")]
pub(crate) fn has_command(name: &str) -> bool {
    find_executable(&[name]).is_some()
}

/// Só usa diretórios absolutos. A ordem dos candidatos tem precedência sobre o PATH.
pub(super) fn find_executable(candidates: &[&str]) -> Option<PathBuf> {
    let paths = env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .collect();
    #[cfg(target_os = "macos")]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    #[cfg(target_os = "linux")]
    dirs.extend(["/usr/bin", "/usr/local/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    #[cfg(windows)]
    if candidates.contains(&"7z.exe") {
        dirs.extend(
            ["ProgramFiles", "ProgramFiles(x86)"]
                .into_iter()
                .filter_map(env::var_os)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join("7-Zip")),
        );
    }
    candidates
        .iter()
        .flat_map(|name| dirs.iter().map(move |d| d.join(name)))
        .find(|path| executable_file(path))
}

pub(super) fn executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.is_file()
    }
}

#[cfg(windows)]
pub fn find_7zip_executable() -> io::Result<PathBuf> {
    find_executable(&["7z.exe", "7za.exe"]).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            t!(
                "7-Zip não encontrado. Instale o 7-Zip para Windows (7z.exe) e tente novamente.",
                "7-Zip not found. Install 7-Zip for Windows (7z.exe) and try again."
            ),
        )
    })
}

#[cfg(unix)]
pub fn find_7zip_executable() -> io::Result<PathBuf> {
    find_executable(&["7z", "7zz", "7za"]).ok_or_else(|| {
        let message = if cfg!(target_os = "macos") {
            t!("Instale o 7-Zip (7zz) para macOS.", "Install 7-Zip (7zz) for macOS.")
        } else {
            t!("7-Zip não encontrado. Instale o pacote '7zip' ou 'p7zip' no Linux e tente novamente.", "7-Zip not found. Install the '7zip' or 'p7zip' package on Linux and try again.")
        };
        io::Error::new(io::ErrorKind::NotFound, message)
    })
}

fn missing_pdftotext() -> PdfExtractError {
    let message = if cfg!(windows) {
        t!(
            "A pesquisa em PDF no Windows requer 'pdftotext.exe' (Poppler) no PATH.",
            "Searching PDFs on Windows requires 'pdftotext.exe' (Poppler) in the PATH."
        )
    } else if cfg!(target_os = "macos") {
        t!(
            "A pesquisa em PDF requer 'pdftotext' (Poppler) para macOS.",
            "Searching PDFs requires 'pdftotext' (Poppler) for macOS."
        )
    } else {
        t!(
            "A pesquisa em arquivos PDF no Linux requer o utilitário 'pdftotext' (pacote poppler / poppler-utils) instalado.",
            "Searching PDF files on Linux requires the 'pdftotext' utility (poppler / poppler-utils package) to be installed."
        )
    };
    PdfExtractError::NotSupported(message.to_owned())
}

pub fn extract_pdf_text(
    path: &Path,
    cancel: &CancelToken,
    max_chars: usize,
) -> Result<String, PdfExtractError> {
    if cancel.is_cancelled() {
        return Err(PdfExtractError::Cancelled);
    }
    static PDFTOTEXT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let executable = if let Some(path) = PDFTOTEXT.get() {
        path
    } else {
        let name = if cfg!(windows) {
            "pdftotext.exe"
        } else {
            "pdftotext"
        };
        let path = find_executable(&[name]).ok_or_else(missing_pdftotext)?;
        PDFTOTEXT.get_or_init(|| path)
    };
    let mut cmd = Command::new(executable);
    cmd.args(["-enc", "UTF-8", "-nopgbrk", "-q", "--"])
        .arg(path)
        .arg("-");
    run_pdftotext(cmd, cancel, max_chars, PDFTOTEXT_TIMEOUT)
}

// Um PDF danificado pode prender o pdftotext; o limite deixa a pesquisa terminar.
// shortcut: um PDF válido que leve mais de 5 min também vira erro, aumentar se houver relatos.
const PDFTOTEXT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

fn run_pdftotext(
    mut cmd: Command,
    cancel: &CancelToken,
    max_chars: usize,
    timeout: Duration,
) -> Result<String, PdfExtractError> {
    configure_background_command(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => missing_pdftotext(),
            _ => PdfExtractError::Io(err),
        })?;
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let stderr_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    let max_bytes = max_chars.saturating_mul(4);
    let read = read_or_kill(&mut child, stdout.take(max_bytes as u64), cancel, timeout)?;
    // Limite atingido ou erro de leitura: encerra sem esperar o resto do arquivo.
    if !read.as_ref().is_ok_and(|raw| raw.len() < max_bytes) {
        let _ = child.kill();
    }
    let status = child.wait().map_err(PdfExtractError::Io)?;
    let err_msg = stderr_handle.join().unwrap_or_default();
    let raw = read.map_err(PdfExtractError::Io)?;
    if cancel.is_cancelled() {
        return Err(PdfExtractError::Cancelled);
    }
    if !status.success() && raw.is_empty() {
        return Err(extraction_failed(err_msg.trim()));
    }
    let mut text = String::from_utf8(raw)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());
    if text.len() > max_chars
        && let Some((end, _)) = text.char_indices().nth(max_chars)
    {
        text.truncate(end);
    }
    Ok(text)
}

/// O pdftotext costuma escrever só no fim. Ler em outra thread deixa o laço ver o cancelamento
/// e o tempo limite, que encerram o processo.
fn read_or_kill(
    child: &mut Child,
    mut output: impl Read + Send + 'static,
    cancel: &CancelToken,
    timeout: Duration,
) -> Result<io::Result<Vec<u8>>, PdfExtractError> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut raw = Vec::new();
        let read = output.read_to_end(&mut raw);
        let _ = tx.send(read.map(|_| raw));
    });
    let started = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(read) => return Ok(read),
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(Err(io::ErrorKind::BrokenPipe.into()));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let cancelled = cancel.is_cancelled();
        if cancelled || started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            // Sem join: as threads de leitura terminam quando os pipes fecham.
            return Err(if cancelled {
                PdfExtractError::Cancelled
            } else {
                PdfExtractError::NotSupported(
                    t!(
                        "O pdftotext demorou demais para ler este PDF.",
                        "pdftotext took too long to read this PDF."
                    )
                    .to_owned(),
                )
            });
        }
    }
}

fn extraction_failed(reason: &str) -> PdfExtractError {
    PdfExtractError::NotSupported(if reason.is_empty() {
        t!(
            "Não foi possível extrair texto do arquivo PDF.",
            "Could not extract text from the PDF file."
        )
        .to_string()
    } else {
        tf!(
            "Não foi possível extrair texto do arquivo PDF: {reason}",
            "Could not extract text from the PDF file: {reason}"
        )
    })
}

/// Use apenas diretórios absolutos, nunca a pasta em que o usuário está navegando.
pub fn find_rclone() -> io::Result<PathBuf> {
    #[cfg(unix)]
    let found = find_executable(&["rclone"]).or_else(|| {
        let path = crate::platform::paths::home_dir().join(".local/bin/rclone");
        executable_file(&path).then_some(path)
    });
    #[cfg(windows)]
    let found = find_executable(&["rclone.exe"]);
    found.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            t!(
                "Instale o rclone e clique em Atualizar conexões.",
                "Install rclone and click Refresh connections."
            ),
        )
    })
}

// shortcut: `sleep` e `yes` do sistema fazem o papel do pdftotext, por isso só em Unix; portar se o CI rodar no Windows.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn pdftotext_runner_stops_on_cancel_timeout_and_limit() {
        let silent = || {
            let mut cmd = Command::new("sleep");
            cmd.arg("30");
            cmd
        };
        let started = Instant::now();
        let cancel = CancelToken::new();
        let result = run_pdftotext(silent(), &cancel, 1024, Duration::from_millis(200));
        assert!(matches!(result, Err(PdfExtractError::NotSupported(_))));

        let stopper = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            stopper.cancel();
        });
        let result = run_pdftotext(silent(), &cancel, 1024, Duration::from_secs(60));
        assert!(matches!(result, Err(PdfExtractError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(10));

        let endless = run_pdftotext(
            Command::new("yes"),
            &CancelToken::new(),
            10,
            Duration::from_secs(60),
        );
        assert_eq!(endless.unwrap(), "y\n".repeat(5));
    }
}
