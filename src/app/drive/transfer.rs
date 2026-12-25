//! Backup, navegação e restauração das pastas guardadas no Drive.
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

use super::process::Runner;
use super::{Entry, Kind, Outcome, Progress, Remote, Stats, invalid, login, private_dir};
use crate::core::models::{folder_display_name, format_size};
use crate::core::paths::is_valid_entry_name;
use crate::platform::fs_ops::is_link_or_reparse;

pub(super) fn valid_item(path: &str) -> bool {
    matches!(path.split('/').next(), Some("Atual" | "Historico"))
        && path.split('/').all(is_valid_entry_name)
}

impl Runner<'_> {
    pub(super) fn browse(&self, remote: &Remote, path: String) -> io::Result<Outcome> {
        if !path.is_empty() && !valid_item(&path) {
            return Err(invalid());
        }
        let json = self.list(
            self.command("lsjson")
                .arg(format!("{}/{path}", remote.root()))
                .args(["--no-mimetype", "--no-modtime", "--drive-skip-shortcuts"]),
        )?;
        let mut entries: Vec<Entry> = serde_json::from_slice(&json)?;
        entries.retain(|e| {
            is_valid_entry_name(&e.name) && (!path.is_empty() || (e.is_dir && valid_item(&e.name)))
        });
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        if path == "Historico" {
            entries.reverse();
        }
        Ok(Outcome::Entries(path, entries))
    }

    pub(super) fn backup(
        &self,
        remote: &Remote,
        paths: &[PathBuf],
        preview: bool,
    ) -> io::Result<Outcome> {
        let sources = prepare(paths, &self.protected_paths()?)?;
        let root = remote.root();
        let date = unique_stamp();
        let mut count = 0;
        let mut bytes = 0;
        for (i, (src, key)) in sources.iter().enumerate() {
            let dest = format!("{root}/Atual/{key}");
            let previous = format!("{root}/Historico/{date}/{key}");
            (self.report)(Progress::Stage(format!(
                "{}/{} · {}",
                i + 1,
                sources.len(),
                folder_display_name(src)
            )));
            let mut cmd = self.command("copy");
            cmd.arg(src).arg(&dest).args([
                "--backup-dir",
                &previous,
                "--create-empty-src-dirs",
                "--drive-skip-shortcuts",
            ]);
            if remote.kind != Kind::Crypt {
                cmd.arg("--checksum");
            }
            if preview {
                cmd.arg("--dry-run");
            }
            let stats = self.transfer(&mut cmd)?;
            count += stats.transfers;
            bytes += stats.bytes;
            if !preview {
                self.verify(remote, src, &dest)?;
            }
        }
        Ok(Outcome::Done(backup_summary(preview, count, bytes)))
    }

    /// Arquivos com credenciais de acesso, que nunca entram em um backup.
    fn protected_paths(&self) -> io::Result<Vec<PathBuf>> {
        let standard = Runner {
            config: None,
            ..self.clone()
        };
        let config = self.run(standard.command("config").arg("file"))?;
        let config = std::str::from_utf8(&config)
            .ok()
            .and_then(|v| v.lines().last())
            .map(PathBuf::from)
            .ok_or_else(invalid)?;
        let mut protected = vec![config, private_dir()];
        if let Some(path) = login::imported_file()? {
            protected.push(path);
        }
        if let Some(custom) = &self.config {
            protected.push(custom.clone());
        }
        Ok(protected)
    }

    fn verify(&self, remote: &Remote, src: &Path, dest: &str) -> io::Result<()> {
        (self.report)(Progress::Stage(
            t!("Verificando integridade…", "Checking integrity…").into(),
        ));
        let check = if remote.kind == Kind::Crypt {
            "cryptcheck"
        } else {
            "check"
        };
        self.run(
            self.command(check)
                .arg(src)
                .arg(dest)
                .args(["--one-way", "--drive-skip-shortcuts"]),
        )?;
        Ok(())
    }

    fn transfer(&self, cmd: &mut Command) -> io::Result<Stats> {
        cmd.args(["--stats=1s", "--stats-log-level=NOTICE"]);
        self.stats(cmd)
    }

    pub(super) fn restore(
        &self,
        remote: &Remote,
        item: &str,
        parent: &Path,
    ) -> io::Result<Outcome> {
        if !parent.is_absolute() || !parent.is_dir() || !valid_item(item) {
            return Err(invalid());
        }
        let dest = parent.join(format!("GTFiles-{}", unique_stamp()));
        fs::create_dir(&dest)?;
        let src = format!("{}/{item}", remote.root());
        self.transfer(self.command("copy").arg(&src).arg(&dest).args([
            "--immutable",
            "--create-empty-src-dirs",
            "--drive-skip-shortcuts",
        ]))?;
        (self.report)(Progress::Stage(
            t!("Verificando restauração…", "Checking restore…").into(),
        ));
        let mut check = self.command("check");
        check.arg(&src).arg(&dest).arg("--drive-skip-shortcuts");
        if remote.kind == Kind::Crypt {
            check.arg("--download");
        }
        self.run(&mut check)?;
        Ok(Outcome::Done(tf!(
            "Restaurado em {}",
            "Restored to {}",
            dest.display()
        )))
    }
}

fn backup_summary(preview: bool, count: u64, bytes: u64) -> String {
    let title = if preview {
        t!("Simulação · nenhum envio", "Preview · nothing uploaded")
    } else {
        t!("Backup verificado", "Backup verified")
    };
    let files = match count {
        0 => {
            return tf!(
                "{title} · Nenhum arquivo novo ou alterado",
                "{title} · No new or changed files"
            );
        }
        1 => t!("1 arquivo", "1 file").to_string(),
        _ => tf!("{count} arquivos", "{count} files"),
    };
    let size = format_size(bytes);
    format!("{title} · {files} · {size}")
}

fn unique_stamp() -> String {
    format!(
        "{}-{}",
        jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H-%M-%S"),
        &Uuid::new_v4().simple().to_string()[..8]
    )
}

pub(super) fn prepare(
    paths: &[PathBuf],
    protected: &[PathBuf],
) -> io::Result<Vec<(PathBuf, String)>> {
    if paths.is_empty() {
        return Err(invalid());
    }
    let protected: Vec<_> = protected
        .iter()
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    let mut sources = Vec::new();
    for path in paths {
        let meta = fs::symlink_metadata(path)
            .map_err(|e| io::Error::other(format!("{} · {e}", path.display())))?;
        if !path.is_absolute() || is_link_or_reparse(&meta) || (!meta.is_dir() && !meta.is_file()) {
            return Err(invalid());
        }
        let path = path.canonicalize()?;
        if protected
            .iter()
            .any(|p| p.starts_with(&path) || path.starts_with(p))
        {
            return Err(io::Error::other(t!(
                "A seleção inclui credenciais de acesso. Escolha apenas as pastas de dados.",
                "This selection includes access credentials. Choose only your data folders."
            )));
        }
        sources.push(path);
    }
    sources.sort();
    let mut result: Vec<(PathBuf, String)> = Vec::new();
    for path in sources {
        if result
            .last()
            .is_some_and(|(parent, _)| path.starts_with(parent))
        {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| is_valid_entry_name(s))
            .ok_or_else(invalid)?;
        let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
        let hash = u64::from_be_bytes(digest[..8].try_into().unwrap());
        let key = format!("{}-{hash:016x}", name.chars().take(48).collect::<String>());
        result.push((path, key));
    }
    Ok(result)
}
