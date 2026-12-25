//! Pastas de rede montadas agora, qualquer que seja o programa que as montou.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::core::network_models::{MountedNetworkShare, NetworkConnectRequest, NetworkUnmountKind};
use crate::platform::linux::fs_ops::effective_uid;
use crate::platform::linux::storage::mount_fields;
use crate::platform::linux::storage_parsers::unescape_mount_path;

static SESSION_KIO_MOUNTS: OnceLock<Mutex<Vec<MountedNetworkShare>>> = OnceLock::new();
static DISMISSED_KIO_MOUNTS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn session_kio_mounts() -> &'static Mutex<Vec<MountedNetworkShare>> {
    SESSION_KIO_MOUNTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn dismissed_kio_mounts() -> &'static Mutex<HashSet<PathBuf>> {
    DISMISSED_KIO_MOUNTS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn list_mounted_network_shares() -> Vec<MountedNetworkShare> {
    let mut shares = Vec::new();
    let kio_roots = add_kernel_mounts(&mut shares);
    add_gvfs_mounts(&mut shares);
    add_kio_mounts(&kio_roots, &mut shares);
    shares
}

/// Acrescenta a montagem, sem repetir o mesmo caminho.
fn add(shares: &mut Vec<MountedNetworkShare>, share: MountedNetworkShare) {
    if !shares.iter().any(|s| s.mount_point == share.mount_point) {
        shares.push(share);
    }
}

/// CIFS, NFS e SSHFS. Devolve as pastas onde o KIO-FUSE está montado.
fn add_kernel_mounts(shares: &mut Vec<MountedNetworkShare>) -> Vec<PathBuf> {
    let mut kio_roots = Vec::new();
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for (source, mount, fs_type) in mounts.lines().filter_map(mount_fields) {
            if fs_type == "fuse.kio-fuse" {
                kio_roots.push(PathBuf::from(unescape_mount_path(mount)));
                continue;
            }

            let (proto_label, unmount_kind) = match fs_type {
                "cifs" | "smb3" => ("SMB", NetworkUnmountKind::KernelUmount),
                "nfs" | "nfs4" => ("NFS", NetworkUnmountKind::KernelUmount),
                "fuse.sshfs" => ("SFTP", NetworkUnmountKind::Fusermount),
                _ => continue,
            };

            let mp = PathBuf::from(unescape_mount_path(mount));
            let src = unescape_mount_path(source);
            let display_name = format_network_mount_name(&src, &mp, proto_label);
            add(
                shares,
                MountedNetworkShare {
                    display_name,
                    mount_point: mp,
                    source: src,
                    protocol_label: proto_label.to_string(),
                    unmount_kind,
                },
            );
        }
    }
    kio_roots
}

fn add_gvfs_mounts(shares: &mut Vec<MountedNetworkShare>) {
    let uid = effective_uid();
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    for entry in entries(&runtime_dir.join("gvfs")) {
        let raw_name = entry.file_name().to_string_lossy().into_owned();
        let (label, proto) = format_gvfs_name(&raw_name);
        add(
            shares,
            MountedNetworkShare {
                display_name: label,
                mount_point: entry.path(),
                source: raw_name,
                protocol_label: proto,
                unmount_kind: NetworkUnmountKind::GioUnmount,
            },
        );
    }
}

/// Primeiro as que o app abriu nesta sessão (com o nome da pasta), depois os servidores das
/// demais.
fn add_kio_mounts(roots: &[PathBuf], shares: &mut Vec<MountedNetworkShare>) {
    let dismissed = dismissed_kio_mounts().lock().unwrap().clone();
    let tracked: Vec<MountedNetworkShare> = {
        let mut guard = session_kio_mounts().lock().unwrap();
        guard.retain(|m| {
            roots.iter().any(|root| m.mount_point.starts_with(root))
                && !dismissed.contains(&m.mount_point)
        });
        guard.clone()
    };
    let mut covered = HashSet::new();
    for m in tracked {
        if let Some(parent) = m.mount_point.parent() {
            covered.insert(parent.to_path_buf());
        }
        add(shares, m);
    }

    for proto_entry in roots.iter().flat_map(|root| entries(root)) {
        let proto_name = proto_entry.file_name().to_string_lossy().into_owned();
        let proto_upper = proto_name.to_ascii_uppercase();
        for host_entry in entries(&proto_entry.path()) {
            let host_name = host_entry.file_name().to_string_lossy().into_owned();
            let host_path = host_entry.path();
            if dismissed.contains(&host_path) || covered.contains(&host_path) {
                continue;
            }
            add(
                shares,
                MountedNetworkShare {
                    display_name: format!("{host_name} ({proto_upper})"),
                    mount_point: host_path,
                    source: format!("{proto_name}://{host_name}"),
                    protocol_label: proto_upper.clone(),
                    unmount_kind: NetworkUnmountKind::SessionManaged,
                },
            );
        }
    }
}

fn entries(dir: &Path) -> impl Iterator<Item = fs::DirEntry> + use<> {
    fs::read_dir(dir).into_iter().flatten().flatten()
}

fn format_network_mount_name(src: &str, mp: &Path, proto: &str) -> String {
    let trimmed = src.trim_start_matches("//");
    if !trimmed.is_empty() && trimmed.len() <= 48 {
        format!("{trimmed} ({proto})")
    } else {
        let leaf = mp
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| src.to_string());
        format!("{leaf} ({proto})")
    }
}

fn format_gvfs_name(raw: &str) -> (String, String) {
    if let Some((kind, rest)) = raw.split_once(':') {
        let mut server = None;
        let mut share = None;
        for kv in rest.split(',') {
            if let Some((k, v)) = kv.split_once('=') {
                match k {
                    "server" | "host" => server = Some(v),
                    "share" => share = Some(v),
                    _ => {}
                }
            }
        }
        let proto = if kind.starts_with("smb") {
            "SMB"
        } else if kind.starts_with("sftp") {
            "SFTP"
        } else if kind.starts_with("ftp") {
            "FTP"
        } else if kind.starts_with("dav") {
            "WebDAV"
        } else {
            t!("REDE", "NETWORK")
        };
        if let (Some(srv), Some(sh)) = (server, share) {
            return (format!("{srv}/{sh} ({proto})"), proto.to_string());
        }
        if let Some(srv) = server {
            return (format!("{srv} ({proto})"), proto.to_string());
        }
    }
    (
        tf!("{raw} (REDE)", "{raw} (NETWORK)"),
        t!("REDE", "NETWORK").to_string(),
    )
}

/// Guarda o nome da pasta que o usuário abriu: o KIO-FUSE só mostra o servidor.
pub(super) fn register_kio_session_mount(req: &NetworkConnectRequest, mount_point: &Path) {
    {
        let mut dismissed = dismissed_kio_mounts().lock().unwrap();
        dismissed.remove(mount_point);
        if let Some(parent) = mount_point.parent() {
            dismissed.remove(parent);
        }
    }
    let entry = MountedNetworkShare {
        display_name: req.display_label(),
        mount_point: mount_point.to_path_buf(),
        source: req.build_uri(false),
        protocol_label: req.protocol.short_badge().to_string(),
        unmount_kind: NetworkUnmountKind::SessionManaged,
    };
    let mut guard = session_kio_mounts().lock().unwrap();
    if let Some(existing) = guard.iter_mut().find(|m| m.mount_point == mount_point) {
        *existing = entry;
    } else {
        guard.push(entry);
    }
}

/// O KIO-FUSE desmonta sozinho: aqui a pasta só sai da lista.
pub(super) fn dismiss_kio_mount(mount_point: &Path) {
    session_kio_mounts()
        .lock()
        .unwrap()
        .retain(|m| m.mount_point != mount_point);
    dismissed_kio_mounts()
        .lock()
        .unwrap()
        .insert(mount_point.to_path_buf());
}

pub(super) fn is_path_mounted(path: &Path) -> bool {
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return false;
    };
    let target = path.to_string_lossy();
    mounts.lines().any(|line| {
        line.split_whitespace()
            .nth(1)
            .map(unescape_mount_path)
            .as_deref()
            == Some(target.as_ref())
    })
}
