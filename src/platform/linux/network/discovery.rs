//! Computadores e pastas compartilhadas visíveis na rede.
use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::credentials::TempSecretFile;
use crate::core::network_models::{
    DiscoveredHost, NetworkProtocol, NetworkShare, parse_network_uri, split_host_port,
};
use crate::platform::linux::network_parsers::{
    merge_discovered_host, parse_avahi_output, parse_smbclient_shares,
};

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
        let ips = parse_nmblookup_ips(&out);
        let resolved: Vec<(String, String)> = std::thread::scope(|scope| {
            let handles: Vec<_> = ips
                .into_iter()
                .map(|ip| {
                    scope.spawn(move || {
                        let name = resolve_netbios_name(&ip).unwrap_or_else(|| ip.clone());
                        (ip, name)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        for (ip, name) in resolved {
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
        return Err(t!(
            "Informe o nome ou IP do computador na rede.",
            "Enter the name or IP of the computer on the network."
        )
        .to_string());
    }

    let mut cmd = Command::new("smbclient");
    cmd.args(["-g", "-t", "8"]);
    if let Some(p) = port {
        cmd.args(["-p", &p.to_string()]);
    }
    cmd.args(["-L", &format!("//{clean_host}")]);

    let credentials = TempSecretFile::create(username, password, domain)?;
    match &credentials {
        Some(file) => cmd.arg("-A").arg(&file.path),
        None => cmd.arg("-N"),
    };

    cmd.stdin(Stdio::null());
    let output = cmd.output().map_err(|err| {
        tf!(
            "`smbclient` não encontrado ({err}). Instale o pacote `smbclient` (Samba).",
            "`smbclient` not found ({err}). Install the `smbclient` package (Samba)."
        )
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let shares = parse_smbclient_shares(&stdout, &clean_host);

    if output.status.success() || !shares.is_empty() {
        return Ok(shares);
    }

    Err(smb_list_error(&clean_host, &stdout, stderr.trim()))
}

fn smb_list_error(clean_host: &str, stdout: &str, stderr: &str) -> String {
    let combined = format!("{stdout}\n{stderr}");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("nt_status_access_denied")
        || lower.contains("nt_status_logon_failure")
        || lower.contains("session setup failed")
    {
        return t!(
            "O servidor exige usuário e senha para listar as pastas compartilhadas.",
            "The server requires a username and password to list the shared folders."
        )
        .to_string();
    }
    if lower.contains("nt_status_host_unreachable")
        || lower.contains("nt_status_connection_refused")
        || lower.contains("nt_status_unsuccessful")
        || lower.contains("connection to")
    {
        return tf!(
            "Não foi possível conectar ao computador \"{clean_host}\". Verifique se está ligado e com compartilhamento SMB ativo.",
            "Could not connect to the computer \"{clean_host}\". Check that it is on and has SMB sharing enabled."
        );
    }
    tf!(
        "Não foi possível listar pastas de \"{clean_host}\": {}",
        "Could not list the folders of \"{clean_host}\": {}",
        stderr
    )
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
