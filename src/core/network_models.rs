//! Locais de rede: protocolos, atalhos salvos, conexões e compartilhamentos montados.
mod uri;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use self::uri::parse_network_uri;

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

/// O que identifica um lugar da rede: protocolo, servidor, porta e pasta.
type Location = (NetworkProtocol, String, Option<u16>, String);

fn location(protocol: NetworkProtocol, host: &str, port: Option<u16>, share: &str) -> Location {
    let (mut host, port) = split_host_port(host, port);
    host.make_ascii_lowercase();
    let mut share = normalize_share_for_protocol(protocol, share);
    if protocol == NetworkProtocol::Smb {
        share.make_ascii_lowercase();
    }
    (protocol, host, port, share)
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

    /// Os dois atalhos levam ao mesmo lugar, ainda que com outro nome ou usuário.
    pub fn matches_key(&self, other: &Self) -> bool {
        self.location() == other.location()
    }

    fn location(&self) -> Location {
        location(self.protocol, &self.host, self.port, &self.share_or_path)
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
        let share = self
            .share_or_path
            .trim()
            .trim_matches(['/', '\\'])
            .replace('/', "\\");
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
            "O campo {label} não pode conter quebras de linha.",
            "The {label} field cannot contain line breaks."
        ));
    }
    Ok(())
}

/// Checks whether a mounted share matches a saved `NetworkBookmark`.
pub fn mounted_share_matches_bookmark(share: &MountedNetworkShare, bm: &NetworkBookmark) -> bool {
    if !share
        .protocol_label
        .eq_ignore_ascii_case(bm.protocol.short_badge())
    {
        return false;
    }
    let wanted = bm.location();
    let source = share.source.as_str();
    if let Some(uri) = parse_network_uri(source)
        && location(uri.protocol, &uri.host, uri.port, &uri.share_or_path) == wanted
    {
        return true;
    }
    // O kernel mostra SMB como `//servidor/pasta` e NFS como `servidor:/pasta`, sem a porta.
    let unc = source
        .strip_prefix("//")
        .or_else(|| source.strip_prefix("\\\\"))
        .map(|unc| unc.replace('\\', "/"));
    if let Some((host, path)) = unc.as_ref().and_then(|unc| unc.split_once('/'))
        && location(NetworkProtocol::Smb, host, bm.port, path) == wanted
    {
        return true;
    }
    source.split_once(':').is_some_and(|(host, path)| {
        bm.protocol == NetworkProtocol::Nfs
            && location(NetworkProtocol::Nfs, host, bm.port, path) == wanted
    })
}
