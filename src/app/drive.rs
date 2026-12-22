//! Backups unidirecionais do GT Files. A API do Google e o OAuth ficam com o rclone.
mod login;
mod process;
pub use login::Login;
mod schedule;
pub use schedule::{Frequency, Schedule};

use crate::core::operation_progress::CancelToken;
use crate::core::paths::is_valid_entry_name;
use crate::platform::{paths, tools};
use process::Runner;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Managed,
    Drive,
    Crypt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub name: String,
    pub kind: Kind,
}

impl Remote {
    fn root(&self) -> String {
        format!("{}:GTFiles", self.name)
    }
}

#[derive(Deserialize)]
struct ConfigEntry {
    name: String,
    #[serde(rename = "type")]
    backend: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

#[derive(Deserialize)]
pub struct Space {
    pub total: Option<u64>,
    pub free: Option<u64>,
}

#[derive(Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stats {
    pub bytes: u64,
    pub total_bytes: u64,
    pub speed: f64,
    pub transfers: u64,
}

pub enum Progress {
    Stage(String),
    Stats(Stats),
    /// Endereço temporário do rclone, restrito ao loopback durante o login.
    LoginUrl(String),
}

pub enum Job {
    Discover,
    Forget,
    Connect(Login),
    Space(Remote),
    Backup {
        remote: Remote,
        sources: Vec<PathBuf>,
        preview: bool,
    },
    Browse(Remote, String),
    Restore {
        remote: Remote,
        item: String,
        parent: PathBuf,
    },
    Scheduled(Schedule),
}

pub enum Outcome {
    MissingTool,
    Remotes(Vec<Remote>),
    Connected(Vec<Remote>, Space),
    Space(Space),
    Entries(String, Vec<Entry>),
    Done(String),
}

fn private_dir() -> PathBuf {
    paths::settings_path().with_file_name("drive")
}

fn managed_config() -> PathBuf {
    private_dir().join("rclone.conf")
}

fn valid_remote(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.starts_with(['-', ' '])
        && !name.ends_with(' ')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_.- ".contains(c))
}

fn valid_item(path: &str) -> bool {
    matches!(path.split('/').next(), Some("Atual" | "Historico"))
        && path.split('/').all(is_valid_entry_name)
}

fn remotes(json: &[u8]) -> io::Result<Vec<Remote>> {
    let entries: Vec<ConfigEntry> = serde_json::from_slice(json)?;
    Ok(entries
        .into_iter()
        .filter_map(|entry| {
            if entry.source != "file" || !valid_remote(&entry.name) {
                return None;
            }
            let kind = match entry.backend.as_str() {
                "drive" => Kind::Drive,
                "crypt" => Kind::Crypt,
                _ => return None,
            };
            Some(Remote {
                name: entry.name,
                kind,
            })
        })
        .collect())
}

/// `listremotes` também lista cadastros abandonados antes da autorização.
/// O rclone mascara os valores em `config redacted`. Só interessa se existem.
fn authorized_profiles(config: &str) -> std::collections::HashSet<&str> {
    let mut names = std::collections::HashSet::new();
    let mut section = None;
    for line in config.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            section = Some(name);
        } else if let Some((key, value)) = line.split_once('=')
            && let Some(name) = section
        {
            let present = match key.trim() {
                "token" | "service_account_file" | "service_account_credentials" => {
                    !value.trim().is_empty()
                }
                "env_auth" | "client_credentials" => value.trim().eq_ignore_ascii_case("true"),
                _ => false,
            };
            if present {
                names.insert(name);
            }
        }
    }
    names
}

pub fn execute(
    job: Job,
    cancel: &CancelToken,
    report: &(dyn Fn(Progress) + Sync),
) -> io::Result<Outcome> {
    let mut claimed = None;
    let _guard = match &job {
        Job::Scheduled(plan) => {
            let file = lock()?;
            claimed = Some(plan.claim()?);
            Some(file)
        }
        Job::Forget | Job::Backup { .. } | Job::Connect(_) => Some(lock()?),
        _ => None,
    };
    let executable = match tools::find_rclone() {
        Err(e) if matches!(job, Job::Discover) && e.kind() == io::ErrorKind::NotFound => {
            return Ok(Outcome::MissingTool);
        }
        result => result?,
    };
    let mut runner = Runner {
        executable,
        config: None,
        cancel,
        report,
    };
    match job {
        Job::Discover => runner.discover().map(Outcome::Remotes),
        Job::Forget => {
            if Schedule::load()?.is_some_and(|p| p.remote.kind == Kind::Managed) {
                return Err(io::Error::other(t!(
                    "Desative o agendamento desta conta primeiro.",
                    "Disable this account’s schedule first."
                )));
            }
            fs::remove_file(managed_config())?;
            let _ = fs::remove_file(login::source_record());
            runner.discover().map(Outcome::Remotes)
        }
        Job::Connect(login) => {
            let space = runner.connect(login)?;
            Ok(Outcome::Connected(runner.discover()?, space))
        }
        Job::Scheduled(plan) => {
            runner.use_remote(&plan.remote)?;
            let done = runner.backup(&plan.remote, &plan.sources, false)?;
            // Se não gravar a nova data, o pior caso é repetir o backup dentro de uma hora.
            if let Some((claimed, next)) = claimed {
                let _ = claimed.finish(&next);
            }
            Ok(done)
        }
        Job::Backup {
            remote,
            sources,
            preview,
        } => {
            runner.use_remote(&remote)?;
            runner.backup(&remote, &sources, preview)
        }
        Job::Space(remote) => {
            runner.use_remote(&remote)?;
            runner.space(&remote.name).map(Outcome::Space)
        }
        Job::Browse(remote, path) => {
            runner.use_remote(&remote)?;
            runner.browse(&remote, path)
        }
        Job::Restore {
            remote,
            item,
            parent,
        } => {
            runner.use_remote(&remote)?;
            runner.restore(&remote, &item, &parent)
        }
    }
}

fn lock() -> io::Result<fs::File> {
    fs::create_dir_all(private_dir())?;
    let file = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(private_dir().join("backup.lock"))?;
    file.try_lock().map_err(|_| {
        io::Error::other(t!(
            "Já há outro backup em execução.",
            "Another backup is running."
        ))
    })?;
    Ok(file)
}

impl Runner<'_> {
    fn configured(&self) -> io::Result<Vec<Remote>> {
        let mut list = remotes(&self.run(self.command("listremotes").arg("--json"))?)?;
        if list.iter().any(|r| r.kind == Kind::Drive) {
            let config = self.run(self.command("config").arg("redacted"))?;
            let config = String::from_utf8_lossy(&config);
            let ready = authorized_profiles(&config);
            list.retain(|r| r.kind != Kind::Drive || ready.contains(r.name.as_str()));
        }
        Ok(list)
    }

    fn discover(&self) -> io::Result<Vec<Remote>> {
        let mut found = Vec::new();
        if managed_config().is_file() {
            found.push(Remote {
                name: "GTFiles".into(),
                kind: Kind::Managed,
            });
        }
        match self.configured() {
            Ok(list) => found.extend(list),
            Err(err) if found.is_empty() || self.cancel.is_cancelled() => return Err(err),
            Err(_) => {} // A configuração gerenciada independe da configuração padrão bloqueada.
        }
        Ok(found)
    }

    fn use_remote(&mut self, remote: &Remote) -> io::Result<()> {
        if remote.kind == Kind::Managed {
            self.config = Some(managed_config());
            if remote.name == "GTFiles"
                && self
                    .configured()?
                    .iter()
                    .any(|r| r.name == remote.name && r.kind == Kind::Drive)
            {
                return Ok(());
            }
        } else if self.configured()?.contains(remote) {
            return Ok(());
        }

        Err(io::Error::other(t!(
            "Conexão indisponível. Atualize a lista.",
            "Connection unavailable. Refresh the list."
        )))
    }

    fn space(&self, name: &str) -> io::Result<Space> {
        let data = self.run(self.command("about").arg(format!("{name}:")).arg("--json"))?;
        Ok(serde_json::from_slice(&data)?)
    }

    fn browse(&self, remote: &Remote, path: String) -> io::Result<Outcome> {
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

    fn backup(&self, remote: &Remote, paths: &[PathBuf], preview: bool) -> io::Result<Outcome> {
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
        let sources = prepare(paths, &protected)?;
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
                crate::core::models::folder_display_name(src)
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
                        .arg(&dest)
                        .args(["--one-way", "--drive-skip-shortcuts"]),
                )?;
            }
        }
        let title = if preview {
            t!("Simulação · nenhum envio", "Preview · nothing uploaded")
        } else {
            t!("Backup verificado", "Backup verified")
        };
        let files = match count {
            0 => {
                return Ok(Outcome::Done(tf!(
                    "{title} · Nenhum arquivo novo ou alterado",
                    "{title} · No new or changed files"
                )));
            }
            1 => t!("1 arquivo", "1 file").to_string(),
            _ => tf!("{count} arquivos", "{count} files"),
        };
        let size = crate::core::models::format_size(bytes);
        Ok(Outcome::Done(format!("{title} · {files} · {size}")))
    }

    fn transfer(&self, cmd: &mut std::process::Command) -> io::Result<Stats> {
        cmd.args(["--stats=1s", "--stats-log-level=NOTICE"]);
        self.stats(cmd)
    }

    fn restore(&self, remote: &Remote, item: &str, parent: &Path) -> io::Result<Outcome> {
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

fn invalid() -> io::Error {
    io::Error::other(t!(
        "Caminho inválido para backup ou restauração.",
        "Invalid backup or restore path."
    ))
}

fn unique_stamp() -> String {
    format!(
        "{}-{}",
        jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H-%M-%S"),
        &Uuid::new_v4().simple().to_string()[..8]
    )
}

fn prepare(paths: &[PathBuf], protected: &[PathBuf]) -> io::Result<Vec<(PathBuf, String)>> {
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
        if !path.is_absolute()
            || crate::platform::fs_ops::is_link_or_reparse(&meta)
            || (!meta.is_dir() && !meta.is_file())
        {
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

#[cfg(test)]
mod tests;
