//! Endereços de rede como texto: URLs e caminhos UNC de compartilhamentos SMB.
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use super::{
    NetworkConnectRequest, NetworkProtocol, normalize_share_for_protocol, split_host_port,
};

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

impl NetworkConnectRequest {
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
}

/// Parses network URLs or SMB UNC paths (`\\host\share`, `smb://...`, `sftp://...`,
/// `nfs://...`, `ftp://...`, `webdav://...`, `davs://...`).
pub fn parse_network_uri(raw: &str) -> Option<NetworkConnectRequest> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(unc) = trimmed.strip_prefix("\\\\") {
        return parse_unc(unc);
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

    let (domain, username, password) = userinfo.map_or((None, None, None), parse_userinfo);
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

/// `servidor\pasta`, já sem as barras iniciais.
fn parse_unc(unc: &str) -> Option<NetworkConnectRequest> {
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
    Some(NetworkConnectRequest {
        protocol: NetworkProtocol::Smb,
        host,
        port,
        share_or_path: share,
        username: None,
        password: None,
        domain: None,
        prefer_kernel_cifs: false,
    })
}

/// Domínio, usuário e senha de `domínio;usuário:senha`; o que falta ou está vazio vira `None`.
fn parse_userinfo(userinfo: &str) -> (Option<String>, Option<String>, Option<String>) {
    let decode = |text: &str| {
        let text = percent_decode_str(text).decode_utf8_lossy().into_owned();
        (!text.is_empty()).then_some(text)
    };
    let (login, password) = userinfo.split_once(':').unwrap_or((userinfo, ""));
    let (domain, username) = login.split_once(';').unwrap_or(("", login));
    (decode(domain), decode(username), decode(password))
}
