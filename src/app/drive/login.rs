//! Login com o cliente compartilhado do rclone ou com um cliente de computador do usuário.
use serde::Deserialize;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::process::Runner;
use super::{Progress, Space, managed_config, private_dir};
use crate::platform::fs_ops::is_link_or_reparse;

pub enum Login {
    Simple,
    Custom { client_id: String, secret: String },
    DesktopFile(PathBuf),
}

// Só o caminho do original. O segredo e os tokens ficam na configuração privada do rclone.
pub(super) fn source_record() -> PathBuf {
    private_dir().join("client-path.json")
}

pub(super) fn imported_file() -> io::Result<Option<PathBuf>> {
    match fs::read(source_record()) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[derive(Deserialize)]
struct Client {
    client_id: String,
    client_secret: String,
}

fn invalid_client() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        t!(
            "Use o arquivo JSON do cliente OAuth do tipo Aplicativo para computador.",
            "Use a JSON file for a Desktop app OAuth client."
        ),
    )
}

impl Client {
    fn read(path: &Path) -> io::Result<Self> {
        // Ignorar endpoints, escopos e demais campos. O rclone usa os próprios
        // endereços do Google. Nunca propagar o conteúdo em erros do serde.
        #[derive(Deserialize)]
        struct Download {
            installed: Client,
        }

        const MAX_BYTES: u64 = 64 * 1024;
        let meta = fs::symlink_metadata(path)?;
        if !path.is_absolute()
            || !meta.is_file()
            || meta.len() > MAX_BYTES
            || is_link_or_reparse(&meta)
        {
            return Err(invalid_client());
        }
        let mut json = Vec::new();
        fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut json)?;
        if json.len() > MAX_BYTES as usize {
            return Err(invalid_client());
        }
        let download: Download = serde_json::from_slice(&json).map_err(|_| invalid_client())?;
        Ok(download.installed)
    }

    fn write_to(&self, file: &mut impl Write) -> io::Result<()> {
        let valid = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        if !self
            .client_id
            .strip_suffix(".apps.googleusercontent.com")
            .is_some_and(valid)
            || !valid(&self.client_secret)
        {
            return Err(invalid_client());
        }
        writeln!(
            file,
            "client_id = {}\nclient_secret = {}",
            self.client_id, self.client_secret
        )
    }
}

impl Runner<'_> {
    pub(super) fn connect(&mut self, login: Login) -> io::Result<Space> {
        if managed_config().try_exists()? {
            return Err(io::Error::other(t!(
                "Já existe uma conta do GT Files. Atualize a lista de contas.",
                "A GT Files account already exists. Refresh the account list."
            )));
        }
        // O segredo não aparece na linha de comando. A configuração só é publicada
        // depois do OAuth, sem substituir conexões existentes ou o rclone.conf do usuário.
        let tmp = tempfile::tempdir_in(private_dir())?;
        let config = tmp.path().join("oauth.conf");
        let mut file = tempfile::NamedTempFile::new_in(tmp.path())?;
        writeln!(file, "[GTFiles]\ntype = drive\nscope = drive.file")?;
        let (client, source) = match login {
            Login::Simple => (None, None),
            Login::Custom { client_id, secret } => (
                Some(Client {
                    client_id,
                    client_secret: secret,
                }),
                None,
            ),
            Login::DesktopFile(path) => (Some(Client::read(&path)?), Some(path.canonicalize()?)),
        };
        if let Some(client) = &client {
            client.write_to(&mut file)?;
        }
        drop(file.persist(&config)?);
        self.config = Some(config.clone());
        let mut authorize = self.command("config");
        authorize.args([
            "update",
            "GTFiles",
            "scope=drive.file",
            "config_is_local=true",
            "--no-output",
        ]);
        if client.is_none() {
            authorize.arg("config_shared_client_id=true");
        }
        self.run(&mut authorize)?;
        (self.report)(Progress::Stage(
            t!("Verificando a conta…", "Checking account…").into(),
        ));
        let space = self.space("GTFiles")?;
        if self.cancel.is_cancelled() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let mut dest = tempfile::NamedTempFile::new_in(private_dir())?;
        io::copy(&mut fs::File::open(config)?, &mut dest)?;
        // Antes de permitir o primeiro backup, proteja a pasta do JSON importado.
        if let Some(path) = source {
            let mut record = tempfile::NamedTempFile::new_in(private_dir())?;
            serde_json::to_writer(&mut record, &path)?;
            record.persist(source_record())?;
        }
        dest.persist_noclobber(managed_config())?;
        self.config = None;
        Ok(space)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_desktop_credentials_are_imported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.json");
        fs::write(
            &path,
            br#"{
            "installed":{
                "client_id":"123-test.apps.googleusercontent.com",
                "client_secret":"test_only",
                "auth_uri":"https://example.invalid",
                "scope":"drive",
                "token":"ignored"
            }
        }"#,
        )
        .unwrap();
        let mut config = Vec::new();
        Client::read(&path).unwrap().write_to(&mut config).unwrap();
        assert_eq!(
            config,
            b"client_id = 123-test.apps.googleusercontent.com\nclient_secret = test_only\n"
        );
    }

    #[test]
    fn invalid_credentials_do_not_leak_or_create_config_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.json");
        for json in [
            r#"{"web":{"client_id":"x.apps.googleusercontent.com","client_secret":"private"}}"#,
            r#"{"type":"service_account","private_key":"private"}"#,
            r#"{"installed":{"client_id":"x.invalid","client_secret":"private"}}"#,
            r#"{"installed":{"client_id":"x.apps.googleusercontent.com","client_secret":"private\nscope=drive"}}"#,
            r#"{"installed":{"client_id":"x.apps.googleusercontent.com","client_secret":""}}"#,
            r#"{"installed":"private"}"#,
        ] {
            fs::write(&path, json).unwrap();
            let mut config = Vec::new();
            let err = Client::read(&path)
                .and_then(|client| client.write_to(&mut config))
                .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            assert!(!err.to_string().contains("private"));
            assert!(config.is_empty());
        }
        fs::write(&path, vec![b' '; 65537]).unwrap();
        assert!(Client::read(&path).is_err());
        assert!(Client::read(dir.path()).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("link.json");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            fs::write(&path, br#"{"installed":{"client_id":"x.apps.googleusercontent.com","client_secret":"test"}}"#).unwrap();
            assert!(Client::read(&link).is_err());
        }
    }
}
