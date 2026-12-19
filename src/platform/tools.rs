use crate::core::operation_progress::CancelToken;
use crate::platform::types::PdfExtractError;
use std::env;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

#[cfg(windows)]
pub fn find_7zip_executable() -> io::Result<PathBuf> {
    let candidates = ["7z.exe", "7za.exe"];
    let mut search_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).collect())
        .unwrap_or_default();

    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = env::var_os(var) {
            let dir = PathBuf::from(pf).join("7-Zip");
            if !search_dirs.contains(&dir) {
                search_dirs.push(dir);
            }
        }
    }

    for name in candidates {
        for dir in &search_dirs {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        t!(
            "7-Zip não encontrado. Instale o 7-Zip para Windows (7z.exe) e tente novamente.",
            "7-Zip not found. Install 7-Zip for Windows (7z.exe) and try again."
        ),
    ))
}

#[cfg(unix)]
fn find_executable(candidates: &[&str]) -> Option<PathBuf> {
    // O Finder costuma iniciar o aplicativo sem os prefixos Homebrew no PATH.
    #[cfg(target_os = "macos")]
    let fallback = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    #[cfg(not(target_os = "macos"))]
    let fallback = ["/usr/bin", "/usr/local/bin", "/bin"];
    let paths = env::var_os("PATH").unwrap_or_default();
    let dirs = env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .chain(fallback.map(PathBuf::from))
        .collect::<Vec<_>>();
    for name in candidates {
        for dir in &dirs {
            let file = dir.join(name);
            if file
                .metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
            {
                return Some(file);
            }
        }
    }
    None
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
    #[cfg(target_os = "macos")]
    let executable = find_executable(&["pdftotext"]).ok_or_else(missing_pdftotext)?;
    #[cfg(target_os = "linux")]
    let executable = "pdftotext";
    #[cfg(windows)]
    let executable = "pdftotext.exe";
    let mut cmd = Command::new(executable);
    configure_background_command(&mut cmd);
    let mut child = match cmd
        .args(["-enc", "UTF-8", "-nopgbrk", "-q", "--"])
        .arg(path)
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(missing_pdftotext());
        }
        Err(err) => return Err(PdfExtractError::Io(err)),
    };

    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();

    let stderr_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });

    let mut raw = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    let max_bytes = max_chars.saturating_mul(4);
    loop {
        if cancel.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stderr_handle.join();
            return Err(PdfExtractError::Cancelled);
        }
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() >= max_bytes {
                    let _ = child.kill();
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_handle.join();
                return Err(PdfExtractError::Io(e));
            }
        }
    }

    let status = child.wait().map_err(PdfExtractError::Io)?;
    let err_msg = stderr_handle.join().unwrap_or_default();
    if cancel.is_cancelled() {
        return Err(PdfExtractError::Cancelled);
    }
    if !status.success() && raw.is_empty() {
        let reason = err_msg.trim();
        return Err(PdfExtractError::NotSupported(if reason.is_empty() {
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
        }));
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

/// Use apenas diretórios absolutos, nunca a pasta em que o usuário está navegando.
pub fn find_rclone() -> io::Result<PathBuf> {
    #[cfg(unix)]
    let found = find_executable(&["rclone"]).or_else(|| {
        let path = crate::platform::paths::home_dir().join(".local/bin/rclone");
        path.metadata().ok().filter(|m| m.is_file() && m.mode() & 0o111 != 0).map(|_| path)
    });
    #[cfg(windows)]
    let found = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("rclone.exe"))
        .find(|file| file.is_file());
    found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound,
        t!("Instale o rclone e clique em Atualizar conexões.", "Install rclone and click Refresh connections.")))
}
