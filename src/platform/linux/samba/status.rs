//! O que o usuário consulta: endereços na rede, situação dos serviços e conexões.
use std::process::Command;

use super::{list_shares, setup};
use crate::platform::linux::elevation;
use crate::platform::tools::has_command;

/// Uma linha do diálogo: rótulo, valor e se está tudo certo.
type StatusRow = (String, String, bool);

/// Endereços pelos quais o compartilhamento é acessado na rede.
pub fn share_addresses(name: &str) -> Vec<(String, String)> {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut out = vec![
        (
            "Windows".to_string(),
            format!("\\\\{}\\{}", host.to_uppercase(), name),
        ),
        (
            "Linux / macOS".to_string(),
            format!("smb://{host}.local/{name}"),
        ),
    ];
    for ip in local_ipv4() {
        out.push((format!("IP {ip}"), format!("smb://{ip}/{name}")));
    }
    out
}

fn local_ipv4() -> Vec<String> {
    let Ok(o) = Command::new("ip")
        .args(["-4", "-o", "addr", "show", "scope", "global"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            it.position(|w| w == "inet")?;
            Some(it.next()?.split('/').next()?.to_string())
        })
        .collect()
}

/// Situação do Samba para o diálogo "Status do Samba".
pub fn samba_status() -> Vec<StatusRow> {
    let installed = has_command("net");
    let writable = setup::can_create_shares();
    let mut rows = vec![
        (
            t!("Samba instalado", "Samba installed").into(),
            yes_or(
                installed,
                t!(
                    "Não (instale o pacote samba)",
                    "No (install the samba package)"
                ),
            ),
            installed,
        ),
        service_row(
            t!("Serviço de arquivos (smb/smbd)", "File service (smb/smbd)"),
            &setup::smb_state(),
            false,
        ),
        service_row(
            t!("Nomes NetBIOS (nmb/nmbd)", "NetBIOS names (nmb/nmbd)"),
            &setup::service_state(&["nmb", "nmbd"]),
            true,
        ),
        (
            t!("Permissão para compartilhar", "Permission to share").into(),
            yes_or(
                writable,
                t!(
                    "Não: use “Preparar agora” na aba Compartilhar",
                    "No: use “Prepare now” on the Share tab"
                ),
            ),
            writable,
        ),
    ];
    if let Some(value) = setup::testparm_value("usershare allow guests") {
        rows.push((
            t!(
                "Convidados permitidos (smb.conf)",
                "Guests allowed (smb.conf)"
            )
            .into(),
            yes_or(
                value.eq_ignore_ascii_case("yes"),
                t!(
                    "Não (usershare allow guests = no)",
                    "No (usershare allow guests = no)"
                ),
            ),
            true,
        ));
    }
    let label = t!("Compartilhamentos de usuário", "User shares").into();
    rows.push(match list_shares() {
        Ok(shares) => {
            let names: Vec<_> = shares.iter().map(|s| s.name.as_str()).collect();
            let value = format!("{} ({})", names.len(), names.join(", "));
            (label, value, true)
        }
        Err(err) => (label, err, false),
    });
    rows
}

fn yes_or(yes: bool, no: &str) -> String {
    if yes { t!("Sim", "Yes") } else { no }.to_owned()
}

/// Um serviço parado só é problema quando os compartilhamentos dependem dele.
fn service_row(label: &str, state: &str, optional: bool) -> StatusRow {
    let value = match state {
        "active" => t!("Em execução", "Running").to_string(),
        "" => t!("Desconhecido", "Unknown").to_string(),
        other => tf!("Parado ({other})", "Stopped ({other})"),
    };
    (label.into(), value, state == "active" || optional)
}

/// Conexões ativas (`pkexec smbstatus --shares`), pois o smbstatus só roda como root.
pub fn samba_connections() -> Result<String, String> {
    let out =
        elevation::run_pkexec_output(&["smbstatus".into(), "--shares".into()], None, "smbstatus")?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
