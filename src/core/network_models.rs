use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

const USERINFO_ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

const PATH_ENCODE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NetworkProtocol {
    Smb,
    Sftp,
    Nfs,
    Ftp,
    WebDav,
    WebDavs,
}

impl NetworkProtocol {
    pub const ALL: &'static [NetworkProtocol] = &[
        NetworkProtocol::Smb,
        NetworkProtocol::Sftp,
        NetworkProtocol::Nfs,
        NetworkProtocol::Ftp,
        NetworkProtocol::WebDav,
        NetworkProtocol::WebDavs,
    ];

    pub fn scheme(self) -> &'static str {
        match self {
            NetworkProtocol::Smb => "smb",
            NetworkProtocol::Sftp => "sftp",
            NetworkProtocol::Nfs => "nfs",
            NetworkProtocol::Ftp => "ftp",
            NetworkProtocol::WebDav => "webdav",
            NetworkProtocol::WebDavs => "webdavs",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NetworkProtocol::Smb => "SMB / Windows (CIFS)",
            NetworkProtocol::Sftp => "SFTP / SSH",
            NetworkProtocol::Nfs => "NFS (Linux / NAS)",
            NetworkProtocol::Ftp => "FTP",
            NetworkProtocol::WebDav => "WebDAV (HTTP)",
            NetworkProtocol::WebDavs => t!("WebDAV Seguro (HTTPS)", "Secure WebDAV (HTTPS)"),
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            NetworkProtocol::Smb => "SMB",
            NetworkProtocol::Sftp => "SFTP",
            NetworkProtocol::Nfs => "NFS",
            NetworkProtocol::Ftp => "FTP",
            NetworkProtocol::WebDav => "WebDAV",
            NetworkProtocol::WebDavs => "WebDAVS",
        }
    }
}

/// Splits `host`, `host:port`, `[ipv6]:port`, or bare IPv6 into `(clean_host, port)`.
pub fn split_host_port(raw_host: &str, explicit_port: Option<u16>) -> (String, Option<u16>) {
    let trimmed = raw_host.trim().trim_start_matches(['/', '\\']);
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some((ipv6, after)) = rest.split_once(']')
    {
        let parsed_port = after
            .strip_prefix(':')
            .and_then(|p| p.trim().parse::<u16>().ok());
        return (ipv6.trim().to_string(), explicit_port.or(parsed_port));
    }

    if trimmed.matches(':').count() == 1
        && let Some((h, p_str)) = trimmed.rsplit_once(':')
        && let Ok(parsed) = p_str.trim().parse::<u16>()
        && !h.trim().is_empty()
    {
        return (h.trim().to_string(), explicit_port.or(Some(parsed)));
    }

    (trimmed.to_string(), explicit_port)
}

pub fn normalize_share_for_protocol(protocol: NetworkProtocol, raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let stripped = replaced.trim_matches('/');
    if stripped.is_empty() {
        return String::new();
    }
    match protocol {
        NetworkProtocol::Nfs | NetworkProtocol::Sftp => format!("/{stripped}"),
        _ => stripped.to_string(),
    }
}

/// Saved network location shortcut (never persists passwords to disk).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct NetworkBookmark {
    pub name: String,
    pub protocol: NetworkProtocol,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub share_or_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default)]
    pub prefer_kernel_cifs: bool,
}

impl NetworkBookmark {
    pub fn normalized(mut self) -> Self {
        let (clean_host, port) = split_host_port(&self.host, self.port);
        self.host = clean_host;
        self.port = port.filter(|&p| p > 0);
        self.share_or_path = normalize_share_for_protocol(self.protocol, &self.share_or_path);
        self.username = self
            .username
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        self.domain = if self.protocol == NetworkProtocol::Smb {
            self.domain
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty())
        } else {
            None
        };
        if self.protocol != NetworkProtocol::Smb {
            self.prefer_kernel_cifs = false;
        }
        let trimmed_name = self.name.trim().to_string();
        self.name = if trimmed_name.is_empty() {
            self.to_connect_request().display_label()
        } else {
            trimmed_name
        };
        self
    }

    pub fn matches_key(&self, other: &Self) -> bool {
        if self.protocol != other.protocol || self.port != other.port {
            return false;
        }
        let (h1, p1) = split_host_port(&self.host, self.port);
        let (h2, p2) = split_host_port(&other.host, other.port);
        if p1 != p2 || !h1.eq_ignore_ascii_case(&h2) {
            return false;
        }
        let s1 = normalize_share_for_protocol(self.protocol, &self.share_or_path);
        let s2 = normalize_share_for_protocol(other.protocol, &other.share_or_path);
        if self.protocol == NetworkProtocol::Smb {
            s1.eq_ignore_ascii_case(&s2)
        } else {
            s1 == s2
        }
    }

    pub fn to_connect_request(&self) -> NetworkConnectRequest {
        let (host, port) = split_host_port(&self.host, self.port);
        NetworkConnectRequest {
            protocol: self.protocol,
            host,
            port,
            share_or_path: self.share_or_path.clone(),
            username: self.username.clone(),
            password: None,
            domain: self.domain.clone(),
            prefer_kernel_cifs: self.prefer_kernel_cifs,
        }
    }

    pub fn display_uri(&self) -> String {
        self.to_connect_request().build_uri(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredHost {
    pub display_name: String,
    pub hostname: String,
    pub address: String,
    pub protocols: Vec<NetworkProtocol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkShare {
    pub name: String,
    pub comment: String,
    pub host: String,
    pub protocol: NetworkProtocol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountedNetworkShare {
    pub display_name: String,
    pub mount_point: PathBuf,
    pub source: String,
    pub protocol_label: String,
    pub unmount_kind: NetworkUnmountKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkUnmountKind {
    KernelUmount,
    Fusermount,
    GioUnmount,
    SessionManaged,
    WindowsWNet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkConnectRequest {
    pub protocol: NetworkProtocol,
    pub host: String,
    pub port: Option<u16>,
    pub share_or_path: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub prefer_kernel_cifs: bool,
}

impl NetworkConnectRequest {
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn validate_connection(&self) -> Result<(), String> {
        if split_host_port(&self.host, self.port).0.is_empty() {
            return Err(t!(
                "Informe o endereço IP ou nome do computador na rede.",
                "Enter the IP address or name of the computer on the network."
            )
            .to_string());
        }
        for (label, value) in [
            (t!("usuário", "username"), &self.username),
            (t!("senha", "password"), &self.password),
            (t!("domínio", "domain"), &self.domain),
        ] {
            if let Some(value) = value {
                validate_credential_value(label, value)?;
            }
        }
        Ok(())
    }

    pub fn build_uri(&self, include_password: bool) -> String {
        let scheme = self.protocol.scheme();
        let (clean_host, port) = split_host_port(&self.host, self.port);
        let mut userinfo = String::new();
        if let Some(ref user) = self.username
            && !user.trim().is_empty()
        {
            if self.protocol == NetworkProtocol::Smb
                && let Some(ref dom) = self.domain
                && !dom.trim().is_empty()
            {
                userinfo.push_str(&utf8_percent_encode(dom.trim(), USERINFO_ENCODE).to_string());
                userinfo.push(';');
            }
            userinfo.push_str(&utf8_percent_encode(user.trim(), USERINFO_ENCODE).to_string());
            if include_password
                && let Some(ref pass) = self.password
                && !pass.is_empty()
            {
                userinfo.push(':');
                userinfo.push_str(&utf8_percent_encode(pass, USERINFO_ENCODE).to_string());
            }
            userinfo.push('@');
        }

        let trimmed_path = self.share_or_path.trim().trim_start_matches(['/', '\\']);
        let path_part = if trimmed_path.is_empty() {
            String::new()
        } else {
            let normalized = trimmed_path.replace('\\', "/");
            format!("/{}", utf8_percent_encode(&normalized, PATH_ENCODE))
        };

        let host_formatted = if clean_host.matches(':').count() > 1 {
            format!("[{clean_host}]")
        } else {
            clean_host
        };
        let port_part = port.map(|p| format!(":{p}")).unwrap_or_default();
        format!("{scheme}://{userinfo}{host_formatted}{port_part}{path_part}")
    }

    pub fn display_label(&self) -> String {
        let (clean_host, port) = split_host_port(&self.host, self.port);
        let host_disp = match port {
            Some(p) => format!("{clean_host}:{p}"),
            None => clean_host,
        };
        let share = self.share_or_path.trim().trim_matches(['/', '\\']);
        if share.is_empty() {
            format!("{host_disp} ({})", self.protocol.short_badge())
        } else {
            format!("{host_disp}/{share} ({})", self.protocol.short_badge())
        }
    }

    pub fn build_windows_unc(&self) -> String {
        let (clean_host, _) = split_host_port(&self.host, self.port);
        let share = self.share_or_path.trim().trim_matches(['/', '\\']).replace('/', "\\");
        if share.is_empty() {
            format!("\\\\{clean_host}")
        } else {
            format!("\\\\{clean_host}\\{share}")
        }
    }
}

/// Validates credential fields against line breaks to prevent credentials-file option injection.
pub fn validate_credential_value(label: &str, value: &str) -> Result<(), String> {
    if value.contains('\n') || value.contains('\r') {
        return Err(tf!(
            "O campo {label} não pode conter quebras de linha.", "The {label} field cannot contain line breaks."
        ));
    }
    Ok(())
}

/// Parses network URLs or Windows-style UNC paths (`\\host\share`, `smb://...`, `sftp://...`,
/// `nfs://...`, `ftp://...`, `webdav://...`, `davs://...`).
pub fn parse_network_uri(raw: &str) -> Option<NetworkConnectRequest> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(unc) = trimmed.strip_prefix("\\\\") {
        let normalized = unc.replace('\\', "/");
        let mut parts = normalized.splitn(2, '/');
        let (host, port) = split_host_port(parts.next()?, None);
        if host.is_empty() {
            return None;
        }
        let share = parts
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('/')
            .to_string();
        return Some(NetworkConnectRequest {
            protocol: NetworkProtocol::Smb,
            host,
            port,
            share_or_path: share,
            username: None,
            password: None,
            domain: None,
            prefer_kernel_cifs: false,
        });
    }

    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let protocol = match scheme_raw.to_ascii_lowercase().as_str() {
        "smb" | "cifs" => NetworkProtocol::Smb,
        "sftp" | "ssh" => NetworkProtocol::Sftp,
        "nfs" => NetworkProtocol::Nfs,
        "ftp" => NetworkProtocol::Ftp,
        "webdav" | "dav" => NetworkProtocol::WebDav,
        "webdavs" | "davs" => NetworkProtocol::WebDavs,
        _ => return None,
    };

    let (authority, path_raw) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx + 1..]),
        None => (rest, ""),
    };

    let (userinfo, host_raw) = match authority.rfind('@') {
        Some(idx) => (Some(&authority[..idx]), &authority[idx + 1..]),
        None => (None, authority),
    };

    let (host, port) = split_host_port(host_raw, None);
    if host.is_empty() {
        return None;
    }

    let mut username = None;
    let mut password = None;
    let mut domain = None;
    if let Some(ui) = userinfo {
        let (u_part, p_part) = match ui.split_once(':') {
            Some((u, p)) => (
                u,
                Some(percent_decode_str(p).decode_utf8_lossy().into_owned()),
            ),
            None => (ui, None),
        };
        if let Some((d, u)) = u_part.split_once(';') {
            let d_dec = percent_decode_str(d).decode_utf8_lossy().into_owned();
            let u_dec = percent_decode_str(u).decode_utf8_lossy().into_owned();
            if !d_dec.is_empty() {
                domain = Some(d_dec);
            }
            if !u_dec.is_empty() {
                username = Some(u_dec);
            }
        } else if !u_part.is_empty() {
            username = Some(percent_decode_str(u_part).decode_utf8_lossy().into_owned());
        }
        password = p_part.filter(|p| !p.is_empty());
    }

    let decoded_path = percent_decode_str(path_raw.trim_matches('/'))
        .decode_utf8_lossy()
        .into_owned();
    let share_or_path = normalize_share_for_protocol(protocol, &decoded_path);

    Some(NetworkConnectRequest {
        protocol,
        host,
        port,
        share_or_path,
        username,
        password,
        domain,
        prefer_kernel_cifs: false,
    })
}

pub fn merge_discovered_host(map: &mut BTreeMap<String, DiscoveredHost>, incoming: DiscoveredHost) {
    let key = incoming.hostname.to_ascii_lowercase();
    if let Some(existing) = map.get_mut(&key) {
        let existing_is_v4 = !existing.address.contains(':');
        let incoming_is_v4 = !incoming.address.contains(':');
        if !existing_is_v4 && incoming_is_v4 {
            existing.address = incoming.address;
        }
        for proto in incoming.protocols {
            if !existing.protocols.contains(&proto) {
                existing.protocols.push(proto);
            }
        }
        existing.protocols.sort();
    } else {
        map.insert(key, incoming);
    }
}

/// Pure parser for `avahi-browse -a -t -r -p` machine-readable lines.
pub fn parse_avahi_output(raw: &str) -> Vec<DiscoveredHost> {
    let mut map: BTreeMap<String, DiscoveredHost> = BTreeMap::new();
    for line in raw.lines() {
        if !line.starts_with("=;") {
            continue;
        }
        let cols: Vec<&str> = line.split(';').collect();
        if cols.len() < 9 {
            continue;
        }
        let iface = cols[1];
        let service_name = unescape_avahi_field(cols[3]);
        let service_type = cols[4];
        let hostname = cols[6].trim();
        let address = cols[7].trim();

        if iface == "lo" || address.starts_with("127.") || address == "::1" {
            continue;
        }
        if address.starts_with("fe80:") {
            continue;
        }

        let Some(protocol) = map_avahi_service_to_protocol(service_type) else {
            continue;
        };
        if hostname.is_empty() && address.is_empty() {
            continue;
        }

        let display_name = if !service_name.is_empty() {
            service_name
        } else {
            hostname.trim_end_matches(".local").to_string()
        };
        let effective_host = if !hostname.is_empty() {
            hostname.to_string()
        } else {
            address.to_string()
        };

        merge_discovered_host(
            &mut map,
            DiscoveredHost {
                display_name,
                hostname: effective_host,
                address: address.to_string(),
                protocols: vec![protocol],
            },
        );
    }
    map.into_values().collect()
}

fn map_avahi_service_to_protocol(service_type: &str) -> Option<NetworkProtocol> {
    match service_type {
        "_smb._tcp" | "Microsoft Windows Network" => Some(NetworkProtocol::Smb),
        "_sftp-ssh._tcp" | "SFTP File Transfer" => Some(NetworkProtocol::Sftp),
        "_nfs._tcp" | "Network File System" => Some(NetworkProtocol::Nfs),
        "_ftp._tcp" | "FTP File Transfer" => Some(NetworkProtocol::Ftp),
        "_webdav._tcp" | "WebDAV File Share" => Some(NetworkProtocol::WebDav),
        "_webdavs._tcp" | "Secure WebDAV File Share" => Some(NetworkProtocol::WebDavs),
        _ => None,
    }
}

fn unescape_avahi_field(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
            && let Ok(code) = std::str::from_utf8(&bytes[i + 1..i + 4])
                .ok()
                .and_then(|s| s.parse::<u8>().ok())
                .ok_or(())
        {
            out.push(code);
            i += 4;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Pure parser for `smbclient -g -L //host` (greppable `Type|Name|Comment`).
pub fn parse_smbclient_shares(raw: &str, host: &str) -> Vec<NetworkShare> {
    let mut shares = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Disk|") {
            let (name, comment) = match rest.split_once('|') {
                Some((n, c)) => (n.trim(), c.trim()),
                None => (rest.trim(), ""),
            };
            if !name.is_empty() && !name.ends_with('$') {
                shares.push(NetworkShare {
                    name: name.to_string(),
                    comment: comment.to_string(),
                    host: host.to_string(),
                    protocol: NetworkProtocol::Smb,
                });
            }
        }
    }
    shares
}

/// Checks whether a mounted share matches a saved `NetworkBookmark`.
pub fn mounted_share_matches_bookmark(share: &MountedNetworkShare, bm: &NetworkBookmark) -> bool {
    if !share
        .protocol_label
        .eq_ignore_ascii_case(bm.protocol.short_badge())
    {
        return false;
    }
    if let Some(parsed) = parse_network_uri(&share.source) {
        let candidate = NetworkBookmark {
            name: String::new(),
            protocol: parsed.protocol,
            host: parsed.host,
            port: parsed.port,
            share_or_path: parsed.share_or_path,
            username: parsed.username,
            domain: parsed.domain,
            prefer_kernel_cifs: false,
        };
        if candidate.matches_key(bm) {
            return true;
        }
    }
    if let Some(unc_like) = share
        .source
        .strip_prefix("//")
        .or_else(|| share.source.strip_prefix("\\\\"))
    {
        let normalized = unc_like.replace('\\', "/");
        let mut parts = normalized.splitn(2, '/');
        if let (Some(h), Some(sh)) = (parts.next(), parts.next()) {
            let candidate = NetworkBookmark {
                name: String::new(),
                protocol: NetworkProtocol::Smb,
                host: h.to_string(),
                port: bm.port,
                share_or_path: sh.to_string(),
                username: None,
                domain: None,
                prefer_kernel_cifs: false,
            };
            if candidate.matches_key(bm) {
                return true;
            }
        }
    }
    if let Some((h, exp)) = share.source.split_once(':')
        && bm.protocol == NetworkProtocol::Nfs
    {
        let candidate = NetworkBookmark {
            name: String::new(),
            protocol: NetworkProtocol::Nfs,
            host: h.to_string(),
            port: bm.port,
            share_or_path: exp.to_string(),
            username: None,
            domain: None,
            prefer_kernel_cifs: false,
        };
        if candidate.matches_key(bm) {
            return true;
        }
    }
    false
}
