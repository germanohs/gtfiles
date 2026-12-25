//! Montagem em uma pasta do usuário: CIFS e NFS pelo kernel (com senha de administrador) e SSHFS.
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::credentials::TempSecretFile;
use super::mounted::{is_path_mounted, register_kio_session_mount};
use super::vfs::try_mount_kio_fuse;
use super::{humanize_network_error, is_definitive_remote_error};
use crate::core::network_models::{NetworkConnectRequest, split_host_port};
use crate::platform::linux::elevation::run_pkexec_output;
use crate::platform::linux::fs_ops::effective_uid;

pub(super) fn mount_kernel_cifs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let (host, port) = split_host_port(&req.host, req.port);
    let share = req
        .share_or_path
        .trim()
        .trim_matches(['/', '\\'])
        .replace('\\', "/");
    let remote = format!("//{host}/{share}");
    let mount_dir = user_mount_dir("smb", &host, &share)?;

    if is_path_mounted(&mount_dir) {
        return Ok(mount_dir);
    }

    let uid = effective_uid();
    // SAFETY: a chamada não recebe nada e nunca falha.
    let gid = unsafe { libc::getegid() };

    let mut opts = format!("uid={uid},gid={gid},iocharset=utf8,file_mode=0644,dir_mode=0755");
    if let Some(p) = port {
        opts.push_str(&format!(",port={p}"));
    }
    let credentials = TempSecretFile::create(
        req.username.as_deref(),
        req.password.as_deref(),
        req.domain.as_deref(),
    )?;
    match &credentials {
        Some(file) => opts.push_str(&format!(",credentials={}", file.path.display())),
        None => opts.push_str(",guest"),
    }

    mount_network_fs("cifs", &remote, mount_dir, Some(opts))
}

fn mount_network_fs(
    kind: &str,
    remote: &str,
    mount_dir: PathBuf,
    options: Option<String>,
) -> Result<PathBuf, String> {
    let mut args = vec![
        "mount".into(),
        "-t".into(),
        kind.into(),
        remote.into(),
        mount_dir.clone().into_os_string(),
    ];
    if let Some(opts) = options {
        args.extend(["-o".into(), opts.into()]);
    }
    let output = run_pkexec_output(&args, None, &format!("mount -t {kind}"));
    if output.as_ref().is_ok_and(|out| out.status.success()) {
        return Ok(mount_dir);
    }
    let _ = fs::remove_dir(&mount_dir);
    let output = output?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if kind == "cifs"
        && (stderr.to_ascii_lowercase().contains("permission denied")
            || stderr.contains("error(13)"))
    {
        return Err(t!("Acesso negado pelo servidor SMB. Verifique usuário, senha e domínio/grupo de trabalho.", "Access denied by the SMB server. Check the username, password and domain/workgroup.").to_string());
    }
    Err(tf!(
        "Não foi possível montar `{remote}` via {kind}.\n\nDetalhes: {stderr}",
        "Could not mount `{remote}` via {kind}.\n\nDetails: {stderr}"
    ))
}

pub(super) fn connect_nfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let (host, port) = split_host_port(&req.host, req.port);
    let export_raw = req.share_or_path.trim();
    if export_raw.is_empty() {
        return Err(t!(
            "Informe o caminho exportado pelo servidor NFS (ex.: /srv/compartilhado).",
            "Enter the path exported by the NFS server (e.g. /srv/shared)."
        )
        .to_string());
    }
    let export = if export_raw.starts_with('/') {
        export_raw.to_string()
    } else {
        format!("/{export_raw}")
    };

    let uri = req.build_uri(false);
    match try_mount_kio_fuse(&uri) {
        Ok(path) => {
            register_kio_session_mount(req, &path);
            return Ok(path);
        }
        Err(err) if is_definitive_remote_error(&err) => {
            return Err(humanize_network_error(&uri, &err));
        }
        Err(_) => {}
    }

    let remote = format!("{host}:{export}");
    let mount_dir = user_mount_dir("nfs", &host, &export)?;
    if is_path_mounted(&mount_dir) {
        return Ok(mount_dir);
    }

    mount_network_fs("nfs", &remote, mount_dir, port.map(|p| format!("port={p}")))
}

pub(super) fn try_mount_sshfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let (host, port) = split_host_port(&req.host, req.port);
    let remote_path = req.share_or_path.trim();
    let user_prefix = req
        .username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| format!("{u}@"))
        .unwrap_or_default();
    let remote = format!("{user_prefix}{host}:{remote_path}");
    let mount_dir = user_mount_dir(
        "sftp",
        &host,
        if remote_path.is_empty() {
            "home"
        } else {
            remote_path
        },
    )?;
    if is_path_mounted(&mount_dir) {
        return Ok(mount_dir);
    }

    let mut cmd = Command::new("sshfs");
    cmd.arg(&remote)
        .arg(&mount_dir)
        .args(["-o", "reconnect,ServerAliveInterval=15"]);
    if let Some(p) = port {
        cmd.args(["-p", &p.to_string()]);
    }

    if let Some(ref pwd) = req.password
        && !pwd.is_empty()
    {
        cmd.args(["-o", "password_stdin"]);
        cmd.stdin(Stdio::piped());
    } else {
        cmd.args(["-o", "BatchMode=yes"]);
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|err| {
        let _ = fs::remove_dir(&mount_dir);
        tf!("`sshfs` indisponível: {err}", "`sshfs` unavailable: {err}")
    })?;

    if let Some(ref pwd) = req.password
        && !pwd.is_empty()
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = writeln!(stdin, "{pwd}");
    }

    let output = child.wait_with_output().map_err(|e| {
        tf!(
            "Falha ao aguardar `sshfs`: {e}",
            "Failed to wait for `sshfs`: {e}"
        )
    })?;

    if output.status.success() {
        return Ok(mount_dir);
    }
    let _ = fs::remove_dir(&mount_dir);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(tf!(
        "Falha ao montar SFTP `{remote}`:\n{stderr}",
        "Failed to mount SFTP `{remote}`:\n{stderr}"
    ))
}

fn user_mount_dir(prefix: &str, host: &str, share: &str) -> Result<PathBuf, String> {
    let base = crate::platform::linux::paths::xdg_data_home()
        .join("gt-files")
        .join("mounts");
    let safe = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let dir = base.join(format!("{prefix}-{}-{}", safe(host), safe(share)));
    fs::create_dir_all(&dir).map_err(|e| {
        tf!(
            "Não foi possível criar diretório de montagem {}: {e}",
            "Could not create the mount directory {}: {e}",
            dir.display()
        )
    })?;
    Ok(dir)
}
