//! Montagem pelo ambiente de trabalho, sem senha de administrador: KIO-FUSE (KDE) e GVFS (GNOME).
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::core::network_models::{NetworkConnectRequest, NetworkProtocol};

/// Chama `org.kde.KIOFuse.VFS.mountUrl` pelo D-Bus da sessão, com as ferramentas do sistema.
pub(super) fn try_mount_kio_fuse(uri: &str) -> Result<PathBuf, String> {
    // Primeiro o `gdbus` (GLib), depois o `qdbus6` / `qdbus`.
    if let Ok(output) = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--timeout",
            "15",
            "--dest",
            "org.kde.KIOFuse",
            "--object-path",
            "/org/kde/KIOFuse",
            "--method",
            "org.kde.KIOFuse.VFS.mountUrl",
            uri,
        ])
        .stdin(Stdio::null())
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(mounted) = parse_gdbus_string_tuple(&stdout) {
                return kio_mounted_path(&mounted);
            }
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !stderr.is_empty() {
                return Err(stderr);
            }
        }
    }

    for qdbus in ["qdbus6", "qdbus"] {
        if let Ok(output) = Command::new(qdbus)
            .args([
                "org.kde.KIOFuse",
                "/org/kde/KIOFuse",
                "org.kde.KIOFuse.VFS.mountUrl",
                uri,
            ])
            .stdin(Stdio::null())
            .output()
        {
            if output.status.success() {
                return kio_mounted_path(String::from_utf8_lossy(&output.stdout).trim());
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !stderr.is_empty() {
                return Err(stderr);
            }
        }
    }

    Err(t!(
        "Serviço KIO-FUSE indisponível nesta sessão.",
        "KIO-FUSE service unavailable in this session."
    )
    .to_string())
}

fn kio_mounted_path(mounted: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(mounted);
    if path.is_dir() {
        return Ok(path);
    }
    Err(tf!(
        "Caminho retornado pelo KIO-FUSE inacessível: {mounted}",
        "Path returned by KIO-FUSE is inaccessible: {mounted}"
    ))
}

fn parse_gdbus_string_tuple(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    let inner = trimmed.strip_prefix('(')?.strip_suffix(')')?;
    let inner = inner.trim().trim_end_matches(',').trim();
    if inner.len() >= 2
        && ((inner.starts_with('\'') && inner.ends_with('\''))
            || (inner.starts_with('"') && inner.ends_with('"')))
    {
        return Some(inner[1..inner.len() - 1].replace("\\'", "'"));
    }
    None
}

fn resolve_gvfs_local_path(uri: &str) -> Option<PathBuf> {
    let output = Command::new("gio")
        .args(["info", "-a", "standard::name", uri])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        if let Some(rest) = line.trim().strip_prefix("local path:") {
            let p = PathBuf::from(rest.trim());
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

pub(super) fn try_mount_gvfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let uri = req.build_uri(false);
    if let Some(p) = resolve_gvfs_local_path(&uri) {
        return Ok(p);
    }

    if !Path::new("/usr/share/gvfs/mounts").is_dir() {
        return Err(t!(
            "GVFS não está instalado neste sistema.",
            "GVFS is not installed on this system."
        )
        .to_string());
    }

    let mut child = Command::new("gio")
        .args(["mount", &uri])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            tf!(
                "Falha ao executar `gio mount`: {e}",
                "Failed to run `gio mount`: {e}"
            )
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        if let Some(ref u) = req.username
            && !u.trim().is_empty()
        {
            let _ = writeln!(stdin, "{}", u.trim());
            if req.protocol == NetworkProtocol::Smb {
                let _ = writeln!(stdin, "{}", req.domain.as_deref().unwrap_or("WORKGROUP"));
            }
            let _ = writeln!(stdin, "{}", req.password.as_deref().unwrap_or(""));
        } else {
            let _ = writeln!(stdin);
        }
    }

    let output = child.wait_with_output().map_err(|e| {
        tf!(
            "Falha ao aguardar `gio mount`: {e}",
            "Failed to wait for `gio mount`: {e}"
        )
    })?;

    if let Some(p) = resolve_gvfs_local_path(&uri) {
        return Ok(p);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        t!(
            "Não foi possível montar via GVFS.",
            "Could not mount via GVFS."
        )
        .to_string()
    } else {
        stderr
    })
}
