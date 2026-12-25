//! Contas do Google Drive já configuradas no rclone ou pelo próprio GT Files.
use serde::Deserialize;
use std::collections::HashSet;
use std::io;

use super::process::Runner;
use super::{Kind, Remote, Space, managed_config};

#[derive(Deserialize)]
struct ConfigEntry {
    name: String,
    #[serde(rename = "type")]
    backend: String,
    source: String,
}

fn valid_remote(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.starts_with(['-', ' '])
        && !name.ends_with(' ')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_.- ".contains(c))
}

pub(super) fn remotes(json: &[u8]) -> io::Result<Vec<Remote>> {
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
pub(super) fn authorized_profiles(config: &str) -> HashSet<&str> {
    let mut names = HashSet::new();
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

    pub(super) fn discover(&self) -> io::Result<Vec<Remote>> {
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

    pub(super) fn use_remote(&mut self, remote: &Remote) -> io::Result<()> {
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

    pub(super) fn space(&self, name: &str) -> io::Result<Space> {
        let data = self.run(self.command("about").arg(format!("{name}:")).arg("--json"))?;
        Ok(serde_json::from_slice(&data)?)
    }
}
