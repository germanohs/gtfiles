//! Backups unidirecionais do GT Files. A API do Google e o OAuth ficam com o rclone.
mod login;
mod process;
mod remote;
mod schedule;
mod transfer;

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;

pub use self::login::Login;
use self::process::Runner;
pub use self::schedule::{Frequency, Schedule};
use crate::core::operation_progress::CancelToken;
use crate::platform::{paths, tools};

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

fn invalid() -> io::Error {
    io::Error::other(t!(
        "Caminho inválido para backup ou restauração.",
        "Invalid backup or restore path."
    ))
}

#[cfg(test)]
mod tests;
