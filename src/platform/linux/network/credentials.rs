//! Usuário e senha em um arquivo que só o dono lê, apagado ao sair do escopo: assim eles não
//! aparecem nos argumentos do comando.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use uuid::Uuid;

use crate::core::network_models::validate_credential_value;
use crate::platform::linux::fs_ops::effective_uid;

pub(super) struct TempSecretFile {
    pub(super) path: PathBuf,
}

impl TempSecretFile {
    /// `None` para acesso anônimo (sem usuário).
    pub(super) fn create(
        username: Option<&str>,
        password: Option<&str>,
        domain: Option<&str>,
    ) -> Result<Option<Self>, String> {
        let Some(username) = filled(username) else {
            return Ok(None);
        };
        let password = password.unwrap_or("");
        let domain = filled(domain);
        validate_credential_value(t!("usuário", "username"), username)?;
        validate_credential_value(t!("senha", "password"), password)?;
        if let Some(dom) = domain {
            validate_credential_value(t!("domínio", "domain"), dom)?;
        }

        let uid = effective_uid();
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let path = base.join(format!("gt-cred-{uid}-{}.tmp", Uuid::new_v4().simple()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| {
                tf!(
                    "Não foi possível criar arquivo seguro de credenciais: {e}",
                    "Could not create a secure credentials file: {e}"
                )
            })?;
        writeln!(file, "username={username}")
            .and_then(|_| writeln!(file, "password={password}"))
            .and_then(|_| {
                if let Some(dom) = domain {
                    writeln!(file, "domain={dom}")
                } else {
                    Ok(())
                }
            })
            .and_then(|_| file.sync_all())
            .map_err(|e| {
                let _ = fs::remove_file(&path);
                tf!(
                    "Falha ao gravar credenciais temporárias: {e}",
                    "Failed to write temporary credentials: {e}"
                )
            })?;
        Ok(Some(Self { path }))
    }
}

impl Drop for TempSecretFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn filled(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}
