use crate::core::operation_progress::CancelToken;
use crate::platform::types::PdfExtractError;
use std::env;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// O alocador de memória do executável (o `main.rs` liga o jemalloc no Linux).
pub fn allocator_name() -> &'static str {
    if cfg!(target_os = "macos") {
        t!("o do macOS", "macOS system allocator")
    } else {
        "jemalloc"
    }
}

pub fn configure_background_command(_cmd: &mut Command) {}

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
    let message = if cfg!(target_os = "macos") {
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
    #[cfg(not(target_os = "macos"))]
    let executable = "pdftotext";
    let mut child = match Command::new(executable)
        .arg("-enc")
        .arg("UTF-8")
        .arg("-nopgbrk")
        .arg("-q")
        .arg("--")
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
    let text = String::from_utf8_lossy(&raw).into_owned();
    Ok(text.chars().take(max_chars).collect())
}
