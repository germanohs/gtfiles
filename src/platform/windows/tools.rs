use crate::platform::types::PdfExtractError;
use crate::core::operation_progress::CancelToken;
use std::env;
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// O alocador de memória do executável: no Windows, o do próprio sistema.
pub fn allocator_name() -> &'static str {
    t!("o do Windows", "Windows heap")
}

pub fn configure_background_command(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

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
        t!("7-Zip não encontrado. Instale o 7-Zip para Windows (7z.exe) e tente novamente.", "7-Zip not found. Install 7-Zip for Windows (7z.exe) and try again."),
    ))
}

pub fn extract_pdf_text(
    path: &Path,
    cancel: &CancelToken,
    max_chars: usize,
) -> Result<String, PdfExtractError> {
    if cancel.is_cancelled() {
        return Err(PdfExtractError::Cancelled);
    }
    let mut cmd = Command::new("pdftotext.exe");
    cmd.arg("-enc")
        .arg("UTF-8")
        .arg("-nopgbrk")
        .arg("-q")
        .arg("--")
        .arg(path)
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_background_command(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(PdfExtractError::NotSupported(
                t!("A pesquisa em PDF no Windows requer 'pdftotext.exe' (Poppler) no PATH.", "Searching PDFs on Windows requires 'pdftotext.exe' (Poppler) in the PATH.").to_string(),
            ));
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
            t!("Não foi possível extrair texto do arquivo PDF.", "Could not extract text from the PDF file.").to_string()
        } else {
            tf!("Não foi possível extrair texto do arquivo PDF: {reason}", "Could not extract text from the PDF file: {reason}")
        }));
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    Ok(text.chars().take(max_chars).collect())
}
