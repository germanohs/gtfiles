//! O macOS autentica e monta SMB. A navegação usa os pontos de montagem
//! fornecidos pelo sistema, inclusive para conexões feitas pelo Finder.
use std::ffi::CString;
use std::net::Ipv6Addr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::storage::mounts;
use crate::core::network_models::{
    DiscoveredHost, MountedNetworkShare, NetworkConnectRequest, NetworkProtocol, NetworkShare,
    NetworkUnmountKind, parse_network_uri, split_host_port,
};

fn smb_source(source: &str) -> Option<String> {
    // f_mntfromname pode começar por //domínio;usuário@servidor.
    // Remover credenciais antes de montar o texto exibido e comparar atalhos.
    let remote = source
        .strip_prefix("//")
        .or_else(|| source.strip_prefix("smb://"))?;
    let (authority, share) = remote.split_once('/')?;
    let host = authority.rsplit('@').next()?;
    (!host.is_empty() && !share.is_empty()).then(|| format!("smb://{host}/{share}"))
}

pub fn list_mounted_network_shares() -> Vec<MountedNetworkShare> {
    mounts()
        .into_iter()
        .filter(|m| m.network)
        .map(|m| {
            let display_name = m.name();
            let (protocol_label, source) = match m.fs_type.as_str() {
                "smbfs" => ("SMB".into(), smb_source(&m.source)),
                "nfs" => ("NFS".into(), None),
                "webdav" => ("WebDAV".into(), None),
                _ => (m.fs_type.to_ascii_uppercase(), None),
            };
            MountedNetworkShare {
                source: source.unwrap_or_else(|| display_name.clone()),
                display_name,
                mount_point: m.point,
                protocol_label,
                unmount_kind: NetworkUnmountKind::KernelUmount,
            }
        })
        .collect()
}

pub fn validate_request(req: &NetworkConnectRequest) -> Result<(), String> {
    if req.protocol != NetworkProtocol::Smb {
        return Err(t!(
            "Conecte outros protocolos pelo Finder.",
            "Connect other protocols in Finder."
        )
        .into());
    }
    if req.password.is_some() {
        return Err(t!(
            "Informe a senha na janela do macOS.",
            "Enter the password in the macOS dialog."
        )
        .into());
    }
    let (host, port) = split_host_port(&req.host, req.port);
    if host.is_empty()
        || port == Some(0)
        || req.host.contains(['/', '\\', '@', '?', '#'])
        || (host.parse::<Ipv6Addr>().is_err()
            && !host
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
    {
        return Err(t!(
            "Informe apenas o nome ou IP do servidor.",
            "Enter only the server name or IP address."
        )
        .into());
    }
    let share = req.share_or_path.trim();
    if matches!(share, "" | "." | "..")
        || share.contains(['/', '\\'])
        || share.chars().any(char::is_control)
    {
        return Err(t!(
            "Informe o nome do compartilhamento SMB sem subpastas.",
            "Enter the SMB share name without subfolders."
        )
        .into());
    }
    Ok(())
}

fn mounted_smb(req: &NetworkConnectRequest) -> Option<PathBuf> {
    let (host, port) = split_host_port(&req.host, req.port);
    list_mounted_network_shares()
        .into_iter()
        .find_map(|volume| {
            let remote = parse_network_uri(&volume.source)?;
            (remote.protocol == NetworkProtocol::Smb
                && remote.host.eq_ignore_ascii_case(&host)
                && remote.port.unwrap_or(445) == port.unwrap_or(445)
                && remote
                    .share_or_path
                    .eq_ignore_ascii_case(req.share_or_path.trim()))
            .then_some(volume.mount_point)
        })
}

pub fn connect_network_share(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    validate_request(req)?;
    if let Some(path) = mounted_smb(req) {
        return Ok(path);
    }
    // A URL é um argumento separado, nunca código AppleScript. A autenticação
    // fica a cargo do sistema. O nome local pode incluir um sufixo (Dados-1).
    let status = Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv\nmount volume (item 1 of argv)\nend run"])
        .arg(req.build_uri(false))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(t!(
            "A conexão SMB falhou ou foi cancelada.",
            "The SMB connection failed or was canceled."
        )
        .into());
    }
    mounted_smb(req).ok_or_else(|| {
        t!(
            "O macOS não informou a pasta do servidor. Confira os volumes na barra lateral.",
            "macOS did not report the server folder. Check the volumes in the sidebar."
        )
        .into()
    })
}

pub fn disconnect_network_share(share: &MountedNetworkShare) -> Result<(), String> {
    if share.unmount_kind == NetworkUnmountKind::SessionManaged {
        return Ok(());
    }
    // Reconfere o volume de rede no kernel antes de operar. Não aceita um
    // caminho arbitrário, nem força a desmontagem se algum arquivo estiver em uso.
    if !list_mounted_network_shares().contains(share) {
        return Err(t!(
            "A montagem de rede mudou. Atualize a lista.",
            "The network mount changed. Refresh the list."
        )
        .into());
    }
    let path = CString::new(share.mount_point.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: path permanece válida e terminada por NUL até o retorno da chamada.
    if unsafe { libc::unmount(path.as_ptr(), 0) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub fn discover_network_hosts() -> Vec<DiscoveredHost> {
    Vec::new()
}

pub fn list_smb_shares(
    _host: &str,
    _username: Option<&str>,
    _password: Option<&str>,
    _domain: Option<&str>,
) -> Result<Vec<NetworkShare>, String> {
    Err(t!(
        "Consulte os compartilhamentos pelo Finder.",
        "Browse available shares in Finder."
    )
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_credentials_but_preserves_the_share_name() {
        assert_eq!(
            smb_source("//domain;user:secret@nas/Team @ Home").as_deref(),
            Some("smb://nas/Team @ Home")
        );
        assert_eq!(smb_source("//nas/Docs").as_deref(), Some("smb://nas/Docs"));
        assert_eq!(smb_source("//nas"), None);
    }

    #[test]
    fn only_a_single_smb_share_can_be_passed_to_macos() {
        let mut req = parse_network_uri("smb://user@[fd00::10]:445/Team%20Data").unwrap();
        assert!(validate_request(&req).is_ok());
        for host in ["user:pw@server", "server/Docs", "smb://server", "server?x"] {
            req.host = host.into();
            assert!(validate_request(&req).is_err());
        }
        for uri in [
            "smb://user:pw@nas/Docs",
            "smb://nas",
            "smb://nas/../Docs",
            "sftp://nas/data",
        ] {
            assert!(validate_request(&parse_network_uri(uri).unwrap()).is_err());
        }
    }
}
