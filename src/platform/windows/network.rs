//! Compartilhamentos de rede do Windows.
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::WNet::{
    NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W, WNetCancelConnection2W,
    WNetGetConnectionW,
};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;

use crate::core::network_models::{
    DiscoveredHost, MountedNetworkShare, NetworkConnectRequest, NetworkProtocol, NetworkShare,
    NetworkUnmountKind, parse_network_uri, split_host_port,
};
use crate::platform::tools::configure_background_command;
use crate::platform::windows::fs_ops::to_wide_null;

static SESSION_WINDOWS_SHARES: OnceLock<Mutex<Vec<MountedNetworkShare>>> = OnceLock::new();

fn session_shares() -> &'static Mutex<Vec<MountedNetworkShare>> {
    SESSION_WINDOWS_SHARES.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn discover_network_hosts() -> Vec<DiscoveredHost> {
    let mut cmd = Command::new("net");
    cmd.arg("view").stdin(Stdio::null());
    configure_background_command(&mut cmd);
    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut hosts = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("\\\\") {
            let name = rest.split_whitespace().next().unwrap_or("").trim();
            if !name.is_empty() {
                hosts.push(DiscoveredHost {
                    display_name: name.to_string(),
                    hostname: name.to_string(),
                    address: name.to_string(),
                    protocols: vec![NetworkProtocol::Smb],
                });
            }
        }
    }
    hosts
}

pub fn list_smb_shares(
    host: &str,
    _username: Option<&str>,
    _password: Option<&str>,
    _domain: Option<&str>,
) -> Result<Vec<NetworkShare>, String> {
    let (clean_host, _) = if let Some(req) = parse_network_uri(host) {
        (req.host, req.port)
    } else {
        let stripped = host.trim().trim_start_matches(['/', '\\']);
        let host_only = stripped.split(['/', '\\']).next().unwrap_or("");
        split_host_port(host_only, None)
    };
    if clean_host.is_empty() {
        return Err(t!(
            "Informe o nome ou IP do computador na rede.",
            "Enter the name or IP of the computer on the network."
        )
        .to_string());
    }

    let mut cmd = Command::new("net");
    cmd.args(["view", &format!("\\\\{clean_host}"), "/all"])
        .stdin(Stdio::null());
    configure_background_command(&mut cmd);
    let output = cmd.output().map_err(|e| {
        tf!(
            "Falha ao executar `net view`: {e}",
            "Failed to run `net view`: {e}"
        )
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            tf!(
                "Não foi possível listar compartilhamentos em \\\\{clean_host}.",
                "Could not list the shares on \\\\{clean_host}."
            )
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_net_view(&stdout, &clean_host))
}

/// Pastas da tabela do `net view`, sem os compartilhamentos administrativos (`C$`).
fn parse_net_view(stdout: &str, host: &str) -> Vec<NetworkShare> {
    let mut shares = Vec::new();
    let mut in_table = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("---") {
            in_table = true;
            continue;
        }
        if !in_table || trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("command completed") || lower.contains("comando foi conclu") {
            break;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 2
            && (parts[1].eq_ignore_ascii_case("Disk") || parts[1].eq_ignore_ascii_case("Disco"))
        {
            let name = parts[0];
            if !name.ends_with('$') {
                let comment = if parts.len() > 2 {
                    parts[2..].join(" ")
                } else {
                    String::new()
                };
                shares.push(NetworkShare {
                    name: name.to_string(),
                    comment,
                    host: host.to_string(),
                    protocol: NetworkProtocol::Smb,
                });
            }
        }
    }
    shares
}

pub fn list_mounted_network_shares() -> Vec<MountedNetworkShare> {
    let mut shares = Vec::new();
    let mut seen = HashSet::new();
    // SAFETY: a chamada não recebe nada.
    let mask = unsafe { GetLogicalDrives() };
    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root_str = format!("{letter}:\\");
        let wide_root = to_wide_null(OsStr::new(&root_str));
        // SAFETY: `wide_root` termina em NUL.
        if unsafe { GetDriveTypeW(wide_root.as_ptr()) } != DRIVE_REMOTE {
            continue;
        }
        let local_name = to_wide_null(OsStr::new(&format!("{letter}:")));
        let mut remote_buf = [0u16; 512];
        let mut buf_len = remote_buf.len() as u32;
        // SAFETY: `local_name` termina em NUL e `buf_len` é o tamanho de `remote_buf`.
        let rc = unsafe {
            WNetGetConnectionW(local_name.as_ptr(), remote_buf.as_mut_ptr(), &mut buf_len)
        };
        let remote = if rc == NO_ERROR {
            let len = remote_buf.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&remote_buf[..len])
        } else {
            root_str.clone()
        };
        let mp = PathBuf::from(&root_str);
        if seen.insert(mp.clone()) {
            shares.push(MountedNetworkShare {
                display_name: format!("{letter}: {remote} (SMB)"),
                mount_point: mp,
                source: remote,
                protocol_label: "SMB".to_string(),
                unmount_kind: NetworkUnmountKind::WindowsWNet,
            });
        }
    }

    for entry in session_shares().lock().unwrap().iter() {
        if seen.insert(entry.mount_point.clone()) {
            shares.push(entry.clone());
        }
    }
    shares
}

pub fn connect_network_share(req: &NetworkConnectRequest) -> Result<PathBuf, String> {
    req.validate_connection()?;
    if req.protocol != NetworkProtocol::Smb {
        return Err(tf!(
            "No Windows, a montagem nativa de rede suporta compartilhamentos SMB/UNC (\\\\servidor\\pasta). Protocolo selecionado: {}.",
            "On Windows, native network mounting supports SMB/UNC shares (\\\\server\\folder). Selected protocol: {}.",
            req.protocol.label()
        ));
    }

    let unc = req.build_windows_unc();
    let mut remote_w = to_wide_null(OsStr::new(&unc));
    let mut user_full = req
        .username
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if !user_full.is_empty()
        && let Some(dom) = req
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
    {
        user_full = format!("{dom}\\{user_full}");
    }
    let user_w = (!user_full.is_empty()).then(|| to_wide_null(OsStr::new(&user_full)));
    let pass_w = req
        .password
        .as_deref()
        .filter(|p| !p.is_empty())
        .map(|p| to_wide_null(OsStr::new(p)));

    let nr = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: remote_w.as_mut_ptr(),
        ..Default::default()
    };

    // SAFETY: os textos terminam em NUL e vivem até o fim da chamada.
    let rc = unsafe {
        WNetAddConnection2W(
            &nr,
            pass_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            user_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            0,
        )
    };
    let path = PathBuf::from(&unc);
    // NO_ERROR (0) or ERROR_SESSION_CREDENTIAL_CONFLICT (1219) when already connected.
    if rc == NO_ERROR || (rc == 1219 && path.is_dir()) || path.is_dir() {
        let entry = MountedNetworkShare {
            display_name: req.display_label(),
            mount_point: path.clone(),
            source: unc,
            protocol_label: "SMB".to_string(),
            unmount_kind: NetworkUnmountKind::WindowsWNet,
        };
        let mut guard = session_shares().lock().unwrap();
        if !guard.iter().any(|m| m.mount_point == path) {
            guard.push(entry);
        }
        return Ok(path);
    }

    Err(tf!(
        "Falha ao conectar em `{unc}` via Windows SMB (código Win32 {rc}). Verifique credenciais e disponibilidade do servidor.",
        "Failed to connect to `{unc}` via Windows SMB (Win32 code {rc}). Check the credentials and the server availability."
    ))
}

pub fn disconnect_network_share(share: &MountedNetworkShare) -> Result<(), String> {
    let target_str = share.mount_point.to_string_lossy();
    let name_for_wnet = if target_str.len() == 3 && target_str.ends_with(":\\") {
        target_str[..2].to_string()
    } else {
        share.source.clone()
    };
    let wide = to_wide_null(OsStr::new(&name_for_wnet));
    // SAFETY: `wide` termina em NUL.
    let rc = unsafe { WNetCancelConnection2W(wide.as_ptr(), 0, 1) };
    session_shares()
        .lock()
        .unwrap()
        .retain(|m| m.mount_point != share.mount_point);
    if rc == NO_ERROR || rc == 2250 {
        Ok(())
    } else {
        Err(tf!(
            "Não foi possível desconectar {} (código Win32 {rc}).",
            "Could not disconnect {} (Win32 code {rc}).",
            share.display_name
        ))
    }
}
