use crate::core::network_models::{
    merge_discovered_host, parse_avahi_output, parse_network_uri, parse_smbclient_shares,
    split_host_port, validate_credential_value, DiscoveredHost, MountedNetworkShare,
    NetworkConnectRequest, NetworkProtocol, NetworkShare, NetworkUnmountKind,
};
use crate::core::paths::unescape_mount_path;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use uuid::Uuid;

static SESSION_KIO_MOUNTS: OnceLock<Mutex<Vec<MountedNetworkShare>>> = OnceLock::new();
static DISMISSED_KIO_MOUNTS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn session_kio_mounts() -> &'static Mutex<Vec<MountedNetworkShare>> {
    SESSION_KIO_MOUNTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn dismissed_kio_mounts() -> &'static Mutex<HashSet<PathBuf>> {
    DISMISSED_KIO_MOUNTS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn discover_network_hosts() -> Vec<DiscoveredHost> {
    let mut map: BTreeMap<String, DiscoveredHost> = BTreeMap::new();

    if let Ok(out) = run_command_with_timeout(
        "avahi-browse",
        &["-a", "-t", "-r", "-p"],
        Duration::from_secs(3),
    ) {
        for host in parse_avahi_output(&out) {
            merge_discovered_host(&mut map, host);
        }
    }

    if let Ok(out) = run_command_with_timeout("nmblookup", &["*"], Duration::from_secs(2)) {
        for ip in parse_nmblookup_ips(&out) {
            let name = resolve_netbios_name(&ip).unwrap_or_else(|| ip.clone());
            merge_discovered_host(
                &mut map,
                DiscoveredHost {
                    display_name: name.clone(),
                    hostname: name,
                    address: ip,
                    protocols: vec![NetworkProtocol::Smb],
                },
            );
        }
    }

    map.into_values().collect()
}

fn parse_nmblookup_ips(raw: &str) -> Vec<String> {
    let mut ips = Vec::new();
    for line in raw.lines() {
        if let Some(first) = line.split_whitespace().next()
            && first.split('.').count() == 4
            && first.split('.').all(|oct| oct.parse::<u8>().is_ok())
            && !first.starts_with("127.")
            && !ips.iter().any(|existing| existing == first)
        {
            ips.push(first.to_string());
        }
    }
    ips
}

fn resolve_netbios_name(ip: &str) -> Option<String> {
    let out = run_command_with_timeout("nmblookup", &["-A", ip], Duration::from_secs(1)).ok()?;
    for line in out.lines() {
        if line.contains("<00>") && !line.contains("<GROUP>") {
            let name = line.split_whitespace().next()?.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

pub fn list_smb_shares(
    host: &str,
    username: Option<&str>,
    password: Option<&str>,
    domain: Option<&str>,
) -> Result<Vec<NetworkShare>, String> {
    let (clean_host, port) = if let Some(req) = parse_network_uri(host) {
        (req.host, req.port)
    } else {
        let stripped = host.trim().trim_start_matches(['/', '\\']);
        let host_only = stripped.split(['/', '\\']).next().unwrap_or("");
        split_host_port(host_only, None)
    };
    if clean_host.is_empty() {
        return Err(t!("Informe o nome ou IP do computador na rede.", "Enter the name or IP of the computer on the network.").to_string());
    }

    let mut cmd = Command::new("smbclient");
    cmd.args(["-g", "-t", "8"]);
    if let Some(p) = port {
        cmd.args(["-p", &p.to_string()]);
    }
    cmd.args(["-L", &format!("//{clean_host}")]);

    let _auth_guard: Option<TempSecretFile>;
    if let Some(user) = username.map(str::trim).filter(|u| !u.is_empty()) {
        let auth_file = TempSecretFile::create_credentials(
            user,
            password.unwrap_or(""),
            domain.map(str::trim).filter(|d| !d.is_empty()),
        )?;
        cmd.arg("-A").arg(&auth_file.path);
        _auth_guard = Some(auth_file);
    } else {
        cmd.arg("-N");
        _auth_guard = None;
    }

    cmd.stdin(Stdio::null());
    let output = cmd.output().map_err(|err| {
        tf!("`smbclient` não encontrado ({err}). Instale o pacote `smbclient` (Samba).", "`smbclient` not found ({err}). Install the `smbclient` package (Samba).")
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let shares = parse_smbclient_shares(&stdout, &clean_host);

    if output.status.success() || !shares.is_empty() {
        return Ok(shares);
    }

    let combined = format!("{stdout}\n{stderr}");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("nt_status_access_denied")
        || lower.contains("nt_status_logon_failure")
        || lower.contains("session setup failed")
    {
        return Err(
            t!("O servidor exige usuário e senha para listar as pastas compartilhadas.", "The server requires a username and password to list the shared folders.").to_string(),
        );
    }
    if lower.contains("nt_status_host_unreachable")
        || lower.contains("nt_status_connection_refused")
        || lower.contains("nt_status_unsuccessful")
        || lower.contains("connection to")
    {
        return Err(tf!(
            "Não foi possível conectar ao computador \"{clean_host}\". Verifique se está ligado e com compartilhamento SMB ativo.", "Could not connect to the computer \"{clean_host}\". Check that it is on and has SMB sharing enabled."
        ));
    }
    Err(tf!(
        "Não foi possível listar pastas de \"{clean_host}\": {}", "Could not list the folders of \"{clean_host}\": {}",
        stderr.trim()
    ))
}

pub fn list_mounted_network_shares() -> Vec<MountedNetworkShare> {
    let mut shares = Vec::new();
    let mut seen = HashSet::new();
    let mut active_kio_roots: Vec<PathBuf> = Vec::new();

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 {
                continue;
            }
            let src = unescape_mount_path(parts[0]);
            let mp = PathBuf::from(unescape_mount_path(parts[1]));
            let fs_type = parts[2];

            if fs_type == "fuse.kio-fuse" {
                active_kio_roots.push(mp);
                continue;
            }

            let (proto_label, unmount_kind) = match fs_type {
                "cifs" | "smb3" => ("SMB", NetworkUnmountKind::KernelUmount),
                "nfs" | "nfs4" => ("NFS", NetworkUnmountKind::KernelUmount),
                "fuse.sshfs" => ("SFTP", NetworkUnmountKind::Fusermount),
                _ => continue,
            };

            if !seen.insert(mp.clone()) {
                continue;
            }
            let display_name = format_network_mount_name(&src, &mp, proto_label);
            shares.push(MountedNetworkShare {
                display_name,
                mount_point: mp,
                source: src,
                protocol_label: proto_label.to_string(),
                unmount_kind,
            });
        }
    }

    let uid = unsafe { libc::geteuid() };
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));

    let gvfs_dir = runtime_dir.join("gvfs");
    if let Ok(entries) = fs::read_dir(&gvfs_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if seen.insert(p.clone()) {
                let raw_name = entry.file_name().to_string_lossy().into_owned();
                let (label, proto) = format_gvfs_name(&raw_name);
                shares.push(MountedNetworkShare {
                    display_name: label,
                    mount_point: p,
                    source: raw_name,
                    protocol_label: proto,
                    unmount_kind: NetworkUnmountKind::GioUnmount,
                });
            }
        }
    }

    let dismissed = dismissed_kio_mounts().lock().unwrap().clone();
    let tracked: Vec<MountedNetworkShare> = {
        let mut guard = session_kio_mounts().lock().unwrap();
        guard.retain(|m| {
            active_kio_roots
                .iter()
                .any(|root| m.mount_point.starts_with(root))
                && !dismissed.contains(&m.mount_point)
        });
        guard.clone()
    };

    let mut covered_kio_authorities: HashSet<PathBuf> = HashSet::new();
    for m in tracked {
        if let Some(parent) = m.mount_point.parent() {
            covered_kio_authorities.insert(parent.to_path_buf());
        }
        if seen.insert(m.mount_point.clone()) {
            shares.push(m);
        }
    }

    for base in &active_kio_roots {
        if let Ok(protos) = fs::read_dir(base) {
            for proto_entry in protos.flatten() {
                let proto_name = proto_entry.file_name().to_string_lossy().into_owned();
                let proto_upper = proto_name.to_ascii_uppercase();
                if let Ok(hosts) = fs::read_dir(proto_entry.path()) {
                    for host_entry in hosts.flatten() {
                        let host_name = host_entry.file_name().to_string_lossy().into_owned();
                        let host_path = host_entry.path();
                        if dismissed.contains(&host_path)
                            || covered_kio_authorities.contains(&host_path)
                            || !seen.insert(host_path.clone())
                        {
                            continue;
                        }
                        shares.push(MountedNetworkShare {
                            display_name: format!("{host_name} ({proto_upper})"),
                            mount_point: host_path,
                            source: format!("{proto_name}://{host_name}"),
                            protocol_label: proto_upper.clone(),
                            unmount_kind: NetworkUnmountKind::SessionManaged,
                        });
                    }
                }
            }
        }
    }

    shares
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
    (tf!("{raw} (REDE)", "{raw} (NETWORK)"), t!("REDE", "NETWORK").to_string())
}

pub fn connect_network_share(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let (host, _) = split_host_port(&req.host, req.port);
    if host.is_empty() {
        return Err(t!("Informe o endereço IP ou nome do computador na rede.", "Enter the IP address or name of the computer on the network.").to_string());
    }
    if let Some(ref u) = req.username {
        validate_credential_value(t!("usuário", "username"), u)?;
    }
    if let Some(ref p) = req.password {
        validate_credential_value(t!("senha", "password"), p)?;
    }
    if let Some(ref d) = req.domain {
        validate_credential_value(t!("domínio", "domain"), d)?;
    }

    match req.protocol {
        NetworkProtocol::Smb => connect_smb(req),
        NetworkProtocol::Nfs => connect_nfs(req),
        NetworkProtocol::Sftp => connect_sftp(req),
        NetworkProtocol::Ftp | NetworkProtocol::WebDav | NetworkProtocol::WebDavs => {
            connect_user_vfs(req)
        }
    }
}

fn register_kio_session_mount(req: &NetworkConnectRequest, mount_point: &Path) {
    dismissed_kio_mounts().lock().unwrap().remove(mount_point);
    if let Some(parent) = mount_point.parent() {
        dismissed_kio_mounts().lock().unwrap().remove(parent);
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

fn connect_smb(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let share = req.share_or_path.trim().trim_matches(['/', '\\']);
    if share.is_empty() {
        return Err(t!("Informe o nome da pasta compartilhada (ex.: Documentos ou Share).", "Enter the name of the shared folder (e.g. Documents or Share).").to_string());
    }

    if req.prefer_kernel_cifs {
        return mount_kernel_cifs(req);
    }

    let uri_with_creds = req.build_uri(true);
    match try_mount_kio_fuse(&uri_with_creds) {
        Ok(path) => {
            register_kio_session_mount(req, &path);
            return Ok(path);
        }
        Err(err) if is_definitive_remote_error(&err) => {
            return Err(humanize_network_error(&req.build_uri(false), &err));
        }
        Err(_) => {}
    }

    match try_mount_gvfs(req) {
        Ok(path) => return Ok(path),
        Err(err) if is_definitive_remote_error(&err) => {
            return Err(humanize_network_error(&req.build_uri(false), &err));
        }
        Err(_) => {}
    }

    mount_kernel_cifs(req)
}

fn is_definitive_remote_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("authentication")
        || lower.contains("autenticação")
        || lower.contains("access denied")
        || lower.contains("permission denied")
        || lower.contains("logon")
        || lower.contains("password")
        || lower.contains("unknown host")
        || lower.contains("host unreachable")
        || lower.contains("host is down")
        || lower.contains("no route to host")
        || lower.contains("could not connect")
        || lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("does not exist")
        || lower.contains("no such file")
        || lower.contains("not found")
}

fn humanize_network_error(safe_uri: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("authentication")
        || lower.contains("access denied")
        || lower.contains("permission denied")
        || lower.contains("logon")
        || lower.contains("password")
    {
        return tf!(
            "Acesso negado ao conectar em `{safe_uri}`. Verifique usuário, senha e domínio/grupo de trabalho.\n\nDetalhes: {raw}", "Access denied when connecting to `{safe_uri}`. Check the username, password and domain/workgroup.\n\nDetails: {raw}"
        );
    }
    if lower.contains("unknown host")
        || lower.contains("host unreachable")
        || lower.contains("host is down")
        || lower.contains("no route to host")
        || lower.contains("could not connect")
        || lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("timeout")
    {
        return tf!(
            "Não foi possível alcançar `{safe_uri}`. Verifique o endereço IP/nome, porta, rede e se o serviço está ativo.\n\nDetalhes: {raw}", "Could not reach `{safe_uri}`. Check the IP address/name, port, network and whether the service is running.\n\nDetails: {raw}"
        );
    }
    tf!("Falha ao conectar em `{safe_uri}`:\n{raw}", "Failed to connect to `{safe_uri}`:\n{raw}")
}

fn connect_sftp(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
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
    match try_mount_sshfs(req) {
        Ok(path) => Ok(path),
        Err(err) => {
            errors.push(format!("SSHFS: {err}"));
            Err(tf!(
                "Não foi possível conectar via SFTP em `{}`:\n\n{}", "Could not connect via SFTP to `{}`:\n\n{}",
                req.build_uri(false),
                errors.join("\n")
            ))
        }
    }
}

fn connect_user_vfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let uri = req.build_uri(true);
    let mut errors = Vec::new();
    match try_mount_kio_fuse(&uri) {
        Ok(p) => {
            register_kio_session_mount(req, &p);
            return Ok(p);
        }
        Err(e) if is_definitive_remote_error(&e) => {
            return Err(humanize_network_error(&req.build_uri(false), &e));
        }
        Err(e) => errors.push(format!("KIO-FUSE: {e}")),
    }
    match try_mount_gvfs(req) {
        Ok(p) => return Ok(p),
        Err(e) if is_definitive_remote_error(&e) => {
            return Err(humanize_network_error(&req.build_uri(false), &e));
        }
        Err(e) => errors.push(format!("GVFS: {e}")),
    }
    Err(tf!(
        "Não foi possível montar {} no espaço do usuário.\nInstale `kio-fuse` (KDE) ou `gvfs` (GNOME).\n\nDetalhes:\n{}", "Could not mount {} in user space.\nInstall `kio-fuse` (KDE) or `gvfs` (GNOME).\n\nDetails:\n{}",
        req.build_uri(false),
        errors.join("\n")
    ))
}

/// Calls `org.kde.KIOFuse.VFS.mountUrl` over the session D-Bus without linking `gtk4::gio`.
fn try_mount_kio_fuse(uri: &str) -> Result<PathBuf, String> {
    // Try `gdbus` first (standard GLib CLI), falling back to `qdbus6` / `qdbus`.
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
                let path = PathBuf::from(&mounted);
                if path.is_dir() {
                    return Ok(path);
                }
                return Err(tf!(
                    "Caminho retornado pelo KIO-FUSE inacessível: {mounted}", "Path returned by KIO-FUSE is inaccessible: {mounted}"
                ));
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
                let mounted = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let path = PathBuf::from(&mounted);
                if path.is_dir() {
                    return Ok(path);
                }
                return Err(tf!(
                    "Caminho retornado pelo KIO-FUSE inacessível: {mounted}", "Path returned by KIO-FUSE is inaccessible: {mounted}"
                ));
            }
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !stderr.is_empty() {
                return Err(stderr);
            }
        }
    }

    Err(t!("Serviço KIO-FUSE indisponível nesta sessão.", "KIO-FUSE service unavailable in this session.").to_string())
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

fn try_mount_gvfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let uri = req.build_uri(false);
    if let Some(p) = resolve_gvfs_local_path(&uri) {
        return Ok(p);
    }

    if !Path::new("/usr/share/gvfs/mounts").is_dir() {
        return Err(t!("GVFS não está instalado neste sistema.", "GVFS is not installed on this system.").to_string());
    }

    let mut child = Command::new("gio")
        .args(["mount", &uri])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tf!("Falha ao executar `gio mount`: {e}", "Failed to run `gio mount`: {e}"))?;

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

    let output = child
        .wait_with_output()
        .map_err(|e| tf!("Falha ao aguardar `gio mount`: {e}", "Failed to wait for `gio mount`: {e}"))?;

    if let Some(p) = resolve_gvfs_local_path(&uri) {
        return Ok(p);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        t!("Não foi possível montar via GVFS.", "Could not mount via GVFS.").to_string()
    } else {
        stderr
    })
}

fn mount_kernel_cifs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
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

    let uid = unsafe { libc::geteuid() };
    let gid = unsafe { libc::getegid() };

    let _cred_guard: Option<TempSecretFile>;
    let mut opts = format!("uid={uid},gid={gid},iocharset=utf8,file_mode=0644,dir_mode=0755");
    if let Some(p) = port {
        opts.push_str(&format!(",port={p}"));
    }
    if let Some(user) = req
        .username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        let cred = TempSecretFile::create_credentials(
            user,
            req.password.as_deref().unwrap_or(""),
            req.domain
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty()),
        )?;
        opts.push_str(&format!(",credentials={}", cred.path.display()));
        _cred_guard = Some(cred);
    } else {
        opts.push_str(",guest");
        _cred_guard = None;
    }

    let output = Command::new("pkexec")
        .args(["mount", "-t", "cifs", &remote])
        .arg(&mount_dir)
        .args(["-o", &opts])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            tf!(
                "Não foi possível iniciar `pkexec mount -t cifs`: {e}\nVerifique se `cifs-utils` e `polkit` estão instalados.", "Could not start `pkexec mount -t cifs`: {e}\nCheck that `cifs-utils` and `polkit` are installed."
            )
        })?;

    if output.status.success() {
        return Ok(mount_dir);
    }

    let _ = fs::remove_dir(&mount_dir);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("dismissed") || lower.contains("request dismissed") {
        return Err(t!("Autenticação administrativa cancelada pelo usuário.", "Administrative authentication canceled by the user.").to_string());
    }
    if lower.contains("permission denied") || lower.contains("error(13)") {
        return Err(
            t!("Acesso negado pelo servidor SMB. Verifique usuário, senha e domínio/grupo de trabalho.", "Access denied by the SMB server. Check the username, password and domain/workgroup.")
                .to_string(),
        );
    }
    Err(tf!(
        "Não foi possível montar `{remote}` via CIFS.\n\nDetalhes: {stderr}", "Could not mount `{remote}` via CIFS.\n\nDetails: {stderr}"
    ))
}

fn connect_nfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    let (host, port) = split_host_port(&req.host, req.port);
    let export_raw = req.share_or_path.trim();
    if export_raw.is_empty() {
        return Err(
            t!("Informe o caminho exportado pelo servidor NFS (ex.: /srv/compartilhado).", "Enter the path exported by the NFS server (e.g. /srv/shared).").to_string(),
        );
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

    let mut cmd = Command::new("pkexec");
    cmd.args(["mount", "-t", "nfs", &remote]).arg(&mount_dir);
    if let Some(p) = port {
        cmd.args(["-o", &format!("port={p}")]);
    }
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tf!("Não foi possível executar `pkexec mount -t nfs`: {e}", "Could not run `pkexec mount -t nfs`: {e}"))?;

    if output.status.success() {
        return Ok(mount_dir);
    }
    let _ = fs::remove_dir(&mount_dir);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(tf!("Não foi possível montar NFS `{remote}`:\n{stderr}", "Could not mount NFS `{remote}`:\n{stderr}"))
}

fn try_mount_sshfs(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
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

    let output = child
        .wait_with_output()
        .map_err(|e| tf!("Falha ao aguardar `sshfs`: {e}", "Failed to wait for `sshfs`: {e}"))?;

    if output.status.success() {
        return Ok(mount_dir);
    }
    let _ = fs::remove_dir(&mount_dir);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(tf!("Falha ao montar SFTP `{remote}`:\n{stderr}", "Failed to mount SFTP `{remote}`:\n{stderr}"))
}

pub fn disconnect_network_share(share: &MountedNetworkShare) -> Result<(), String> {
    match share.unmount_kind {
        NetworkUnmountKind::KernelUmount => {
            let output = Command::new("pkexec")
                .arg("umount")
                .arg(&share.mount_point)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| tf!("Falha ao executar `pkexec umount`: {e}", "Failed to run `pkexec umount`: {e}"))?;
            if output.status.success() {
                let _ = fs::remove_dir(&share.mount_point);
                Ok(())
            } else {
                Err(tf!(
                    "Não foi possível desmontar {}:\n{}", "Could not unmount {}:\n{}",
                    share.display_name,
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        }
        NetworkUnmountKind::Fusermount => {
            let output = Command::new("fusermount3")
                .arg("-u")
                .arg(&share.mount_point)
                .stdin(Stdio::null())
                .output()
                .or_else(|_| {
                    Command::new("fusermount")
                        .arg("-u")
                        .arg(&share.mount_point)
                        .stdin(Stdio::null())
                        .output()
                })
                .map_err(|e| tf!("Falha ao executar `fusermount3 -u`: {e}", "Failed to run `fusermount3 -u`: {e}"))?;
            if output.status.success() {
                let _ = fs::remove_dir(&share.mount_point);
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        }
        NetworkUnmountKind::GioUnmount => {
            let output = Command::new("gio")
                .args(["mount", "-u"])
                .arg(&share.mount_point)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| tf!("Falha ao executar `gio mount -u`: {e}", "Failed to run `gio mount -u`: {e}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        }
        NetworkUnmountKind::SessionManaged | NetworkUnmountKind::WindowsWNet => {
            session_kio_mounts()
                .lock()
                .unwrap()
                .retain(|m| m.mount_point != share.mount_point);
            dismissed_kio_mounts()
                .lock()
                .unwrap()
                .insert(share.mount_point.clone());
            Ok(())
        }
    }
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
            "Não foi possível criar diretório de montagem {}: {e}", "Could not create the mount directory {}: {e}",
            dir.display()
        )
    })?;
    Ok(dir)
}

fn is_path_mounted(path: &Path) -> bool {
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

fn run_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;

    let stdout_reader = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });

    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }

    let bytes = stdout_reader
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

struct TempSecretFile {
    path: PathBuf,
}

impl TempSecretFile {
    fn create_credentials(
        username: &str,
        password: &str,
        domain: Option<&str>,
    ) -> Result<Self, String> {
        validate_credential_value(t!("usuário", "username"), username)?;
        validate_credential_value(t!("senha", "password"), password)?;
        if let Some(dom) = domain {
            validate_credential_value(t!("domínio", "domain"), dom)?;
        }

        let uid = unsafe { libc::geteuid() };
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
            .map_err(|e| tf!("Não foi possível criar arquivo seguro de credenciais: {e}", "Could not create a secure credentials file: {e}"))?;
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
                tf!("Falha ao gravar credenciais temporárias: {e}", "Failed to write temporary credentials: {e}")
            })?;
        Ok(Self { path })
    }
}

impl Drop for TempSecretFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
