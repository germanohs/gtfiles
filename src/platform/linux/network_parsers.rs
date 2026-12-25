//! Formatos de saída do avahi-browse e smbclient.
use std::collections::BTreeMap;

use crate::core::network_models::{DiscoveredHost, NetworkProtocol, NetworkShare};

pub(super) fn merge_discovered_host(
    map: &mut BTreeMap<String, DiscoveredHost>,
    incoming: DiscoveredHost,
) {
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
