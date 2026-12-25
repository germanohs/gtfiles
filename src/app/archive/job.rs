//! Execução do 7-Zip: progresso, cancelamento e limpeza da lista temporária.
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::core::operation_progress::CancelToken;

/// Nome do arquivo com a seleção, dentro da pasta temporária da tarefa.
pub(super) const LIST_FILE: &str = "selection.txt";

pub struct SevenZipJob {
    pub executable: PathBuf,
    pub working_directory: PathBuf,
    pub args: Vec<String>,
    pub destination: PathBuf,
    pub(super) temp_dir: Option<PathBuf>,
}

impl SevenZipJob {
    pub fn list_file_path(&self) -> Option<PathBuf> {
        self.temp_dir.as_ref().map(|d| d.join(LIST_FILE))
    }

    /// Runs 7-Zip without shell interpretation, polling cancellation and parsing progress percentage.
    pub fn run<F>(&self, cancel: &CancelToken, mut on_progress: Option<F>) -> io::Result<i32>
    where
        F: FnMut(u8),
    {
        let mut cmd = Command::new(&self.executable);
        crate::platform::tools::configure_background_command(&mut cmd);
        cmd.current_dir(&self.working_directory)
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            io::Error::new(
                e.kind(),
                tf!(
                    "Não foi possível iniciar o 7-Zip ({}): {e}",
                    "Could not start 7-Zip ({}): {e}",
                    self.executable.display()
                ),
            )
        })?;

        let mut stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stderr_thread = std::thread::spawn(move || {
            if let Some(mut se) = stderr {
                let _ = io::copy(&mut se, &mut io::sink());
            }
        });

        if let Some(out) = &mut stdout {
            let mut buf = [0u8; 512];
            let mut pending = String::new();
            loop {
                if cancel.is_cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_thread.join();
                    return Ok(255);
                }
                match out.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(report) = &mut on_progress {
                            report_percentages(&mut pending, &buf[..n], report);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }

        let status = child.wait()?;
        let _ = stderr_thread.join();
        if cancel.is_cancelled() {
            return Ok(255);
        }
        Ok(status.code().unwrap_or(2))
    }
}

impl Drop for SevenZipJob {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp_dir {
            let _ = fs::remove_file(dir.join(LIST_FILE));
            let _ = fs::remove_dir(dir); // Only our unique job directory, and only if empty.
        }
    }
}

/// Entrega cada porcentagem completa dos avisos do `-bsp1` (`  42%`). O que sobra espera o próximo trecho.
fn report_percentages(pending: &mut String, chunk: &[u8], report: &mut impl FnMut(u8)) {
    pending.push_str(&String::from_utf8_lossy(chunk));
    while let Some(pct_idx) = pending.find('%') {
        let prefix = pending[..pct_idx].trim_end();
        let start = prefix
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| i + 1);
        if let Ok(val) = prefix[start..].parse::<u8>() {
            report(val.min(100));
        }
        pending.drain(..=pct_idx);
    }
    if pending.len() > 256 {
        pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_split_between_reads_are_reported_once() {
        let mut pending = String::new();
        let mut seen = Vec::new();
        for chunk in ["  7%\u{8}\u{8} 4", "2% - file 100", "% 250%", " 9"] {
            report_percentages(&mut pending, chunk.as_bytes(), &mut |p| seen.push(p));
        }
        assert_eq!(seen, [7, 42, 100, 100]);
        assert_eq!(pending, " 9");
    }
}
