//! Pastas de rede no Linux: conectar e desconectar. Cada forma de montar tem o próprio módulo.
mod credentials;
mod discovery;
mod mount;
mod mounted;
mod vfs;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

pub use self::discovery::{discover_network_hosts, list_smb_shares};
use self::mount::{connect_nfs, mount_kernel_cifs, try_mount_sshfs};
pub use self::mounted::list_mounted_network_shares;
use self::mounted::{dismiss_kio_mount, register_kio_session_mount};
use self::vfs::{try_mount_gvfs, try_mount_kio_fuse};
use super::elevation::run_pkexec_output;
use crate::core::network_models::{
    MountedNetworkShare, NetworkConnectRequest, NetworkProtocol, NetworkUnmountKind,
};

pub fn connect_network_share(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    req.validate_connection()?;
    if req.protocol == NetworkProtocol::Nfs {
        return connect_nfs(req);
    }
    if req.protocol == NetworkProtocol::Smb {
        let share = req.share_or_path.trim().trim_matches(['/', '\\']);
        if share.is_empty() {
            return Err(t!(
                "Informe o nome da pasta compartilhada (ex.: Documentos ou Share).",
                "Enter the name of the shared folder (e.g. Documents or Share)."
            )
            .to_string());
        }

        if req.prefer_kernel_cifs {
            return mount_kernel_cifs(req);
        }
    }
    connect_user_vfs(req)
}

fn connect_user_vfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let uri = req.build_uri(true);
    let mut errors = Vec::new();
    match try_mount_kio_fuse(&uri) {
        Ok(path) => {
            register_kio_session_mount(req, &path);
            return Ok(path);
        }
        Err(err) if is_definitive_remote_error(&err) => {
            return Err(humanize_network_error(&req.build_uri(false), &err));
        }
        Err(err) => errors.push(format!("KIO-FUSE: {err}")),
    }
    match try_mount_gvfs(req) {
        Ok(path) => return Ok(path),
        Err(err) if is_definitive_remote_error(&err) => {
            return Err(humanize_network_error(&req.build_uri(false), &err));
        }
        Err(err) => errors.push(format!("GVFS: {err}")),
    }
    if req.protocol == NetworkProtocol::Smb {
        return mount_kernel_cifs(req);
    }
    if req.protocol == NetworkProtocol::Sftp {
        return match try_mount_sshfs(req) {
            Ok(path) => Ok(path),
            Err(err) => {
                errors.push(format!("SSHFS: {err}"));
                Err(tf!(
                    "Não foi possível conectar via SFTP em `{}`:\n\n{}",
                    "Could not connect via SFTP to `{}`:\n\n{}",
                    req.build_uri(false),
                    errors.join("\n")
                ))
            }
        };
    }
    Err(tf!(
        "Não foi possível montar {} no espaço do usuário.\nInstale `kio-fuse` (KDE) ou `gvfs` (GNOME).\n\nDetalhes:\n{}",
        "Could not mount {} in user space.\nInstall `kio-fuse` (KDE) or `gvfs` (GNOME).\n\nDetails:\n{}",
        req.build_uri(false),
        errors.join("\n")
    ))
}

pub fn disconnect_network_share(share: &MountedNetworkShare) -> Result<(), String> {
    match share.unmount_kind {
        NetworkUnmountKind::KernelUmount => {
            let output = run_pkexec_output(
                &["umount".into(), share.mount_point.clone().into_os_string()],
                None,
                "umount",
            )?;
            unmounted(&output).map_err(|details| {
                tf!(
                    "Não foi possível desmontar {}:\n{}",
                    "Could not unmount {}:\n{}",
                    share.display_name,
                    details
                )
            })?;
            let _ = fs::remove_dir(&share.mount_point);
        }
        NetworkUnmountKind::Fusermount => {
            let run = |program: &str| {
                Command::new(program)
                    .arg("-u")
                    .arg(&share.mount_point)
                    .stdin(Stdio::null())
                    .output()
            };
            let output = run("fusermount3")
                .or_else(|_| run("fusermount"))
                .map_err(|e| {
                    tf!(
                        "Falha ao executar `fusermount3 -u`: {e}",
                        "Failed to run `fusermount3 -u`: {e}"
                    )
                })?;
            unmounted(&output)?;
            let _ = fs::remove_dir(&share.mount_point);
        }
        NetworkUnmountKind::GioUnmount => {
            let output = Command::new("gio")
                .args(["mount", "-u"])
                .arg(&share.mount_point)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| {
                    tf!(
                        "Falha ao executar `gio mount -u`: {e}",
                        "Failed to run `gio mount -u`: {e}"
                    )
                })?;
            unmounted(&output)?;
        }
        NetworkUnmountKind::SessionManaged | NetworkUnmountKind::WindowsWNet => {
            dismiss_kio_mount(&share.mount_point);
        }
    }
    Ok(())
}

/// O erro é a saída de erro do comando.
fn unmounted(output: &Output) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

fn authentication_error(lower: &str) -> bool {
    lower.contains("authentication")
        || lower.contains("autenticação")
        || lower.contains("access denied")
        || lower.contains("permission denied")
        || lower.contains("logon")
        || lower.contains("password")
}

fn connection_error(lower: &str) -> bool {
    lower.contains("unknown host")
        || lower.contains("host unreachable")
        || lower.contains("host is down")
        || lower.contains("no route to host")
        || lower.contains("could not connect")
        || lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("timeout")
}

fn is_definitive_remote_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    authentication_error(&lower)
        || connection_error(&lower)
        || lower.contains("does not exist")
        || lower.contains("no such file")
        || lower.contains("not found")
}

fn humanize_network_error(safe_uri: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if authentication_error(&lower) {
        return tf!(
            "Acesso negado ao conectar em `{safe_uri}`. Verifique usuário, senha e domínio/grupo de trabalho.\n\nDetalhes: {raw}",
            "Access denied when connecting to `{safe_uri}`. Check the username, password and domain/workgroup.\n\nDetails: {raw}"
        );
    }
    if connection_error(&lower) {
        return tf!(
            "Não foi possível alcançar `{safe_uri}`. Verifique o endereço IP/nome, porta, rede e se o serviço está ativo.\n\nDetalhes: {raw}",
            "Could not reach `{safe_uri}`. Check the IP address/name, port, network and whether the service is running.\n\nDetails: {raw}"
        );
    }
    tf!(
        "Falha ao conectar em `{safe_uri}`:\n{raw}",
        "Failed to connect to `{safe_uri}`:\n{raw}"
    )
}
