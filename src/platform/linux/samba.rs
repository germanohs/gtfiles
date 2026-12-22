//! Compartilhamento de pastas na rede local via Samba "usershares" (`net usershare`), o mesmo
//! mecanismo da aba Compartilhar do Dolphin. Não precisa de root para criar/alterar/remover
//! compartilhamentos do próprio usuário (basta estar no grupo `sambashare`); root só para a
//! senha do Samba (`smbpasswd -a`) e para corrigir permissões de pastas de outros donos.
use std::ffi::OsString;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub use super::samba_setup::{run_setup, setup_problems};
pub use crate::platform::types::{PermissionIssue, ShareAccess, UserShare};

/// A aba "Compartilhar" das propriedades existe neste sistema.
pub const AVAILABLE: bool = true;

impl ShareAccess {
    pub fn letter(self) -> Option<char> {
        match self {
            ShareAccess::None => None,
            ShareAccess::Read => Some('R'),
            ShareAccess::Full => Some('F'),
            ShareAccess::Deny => Some('D'),
        }
    }

    fn from_letter(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "R" => Some(ShareAccess::Read),
            "F" => Some(ShareAccess::Full),
            "D" => Some(ShareAccess::Deny),
            _ => None,
        }
    }
}

/// Interpreta a saída de `net usershare info` (um ou vários blocos `[nome]`).
pub fn parse_usershare_info(text: &str) -> Vec<UserShare> {
    let mut out: Vec<UserShare> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(UserShare {
                name: name.to_string(),
                path: PathBuf::new(),
                comment: String::new(),
                acl: Vec::new(),
                guest_ok: false,
            });
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "path" => cur.path = PathBuf::from(v),
            "comment" => cur.comment = v.to_string(),
            "guest_ok" => cur.guest_ok = v.trim().eq_ignore_ascii_case("y"),
            "usershare_acl" => cur.acl = parse_acl(v),
            _ => {}
        }
    }
    out
}

/// "Everyone:R,DOMINIO\\usuario:F," → [("Everyone", R), ("usuario", F)].
pub fn parse_acl(v: &str) -> Vec<(String, ShareAccess)> {
    v.split(',')
        .filter_map(|e| {
            let (who, acc) = e.trim().rsplit_once(':')?;
            let who = who.rsplit('\\').next().unwrap_or(who).trim();
            if who.is_empty() {
                return None;
            }
            Some((who.to_string(), ShareAccess::from_letter(acc)?))
        })
        .collect()
}

/// ACL no formato de `net usershare add` (negações primeiro). Sem nenhuma entrada, o Samba
/// usaria "Everyone:R"; aqui isso é explícito.
pub fn build_acl(acl: &[(String, ShareAccess)]) -> String {
    let mut entries: Vec<&(String, ShareAccess)> = acl
        .iter()
        .filter(|(_, a)| *a != ShareAccess::None)
        .collect();
    entries.sort_by_key(|(_, a)| *a != ShareAccess::Deny);
    if entries.is_empty() {
        return "Everyone:R".to_string();
    }
    entries
        .iter()
        .map(|(w, a)| format!("{}:{}", w, a.letter().unwrap_or('R')))
        .collect::<Vec<_>>()
        .join(",")
}

/// Nome de compartilhamento válido para o Samba (até 80 caracteres, sem `%<>*?|/\+=;:",`).
pub fn validate_share_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(t!(
            "Informe o nome do compartilhamento.",
            "Enter the share name."
        )
        .into());
    }
    if n.chars().count() > 80 {
        return Err(t!(
            "O nome pode ter no máximo 80 caracteres.",
            "The name can have at most 80 characters."
        )
        .into());
    }
    if let Some(c) = n
        .chars()
        .find(|c| "%<>*?|/\\+=;:\",".contains(*c) || c.is_control())
    {
        return Err(tf!(
            "O nome não pode conter o caractere “{c}”.",
            "The name cannot contain the character “{c}”."
        ));
    }
    if n.eq_ignore_ascii_case("global")
        || n.eq_ignore_ascii_case("homes")
        || n.eq_ignore_ascii_case("printers")
    {
        return Err(tf!(
            "“{n}” é um nome reservado do Samba.",
            "“{n}” is a reserved Samba name."
        ));
    }
    Ok(())
}

fn net(args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let out = super::samba_setup::run_net_usershare(args).map_err(|e| {
        tf!(
            "Não foi possível executar `net` (instale o pacote samba): {e}",
            "Could not run `net` (install the samba package): {e}"
        )
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            stdout.trim().to_string()
        } else {
            err
        })
    }
}

/// Todos os compartilhamentos de usuário (de todos os usuários) visíveis para este usuário.
pub fn list_shares() -> Result<Vec<UserShare>, String> {
    net(&["info".as_ref()]).map(|t| parse_usershare_info(&t))
}

/// Compartilhamento desta pasta, se houver.
pub fn share_for_path(path: &Path) -> Result<Option<UserShare>, String> {
    let shares = list_shares()?;
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Ok(shares
        .into_iter()
        .find(|s| s.path == path || s.path == canon))
}

/// Cria ou altera (mesmo nome) o compartilhamento. Se o nome mudou, `old_name` só é removido
/// depois que o novo existe: um `add` recusado não pode apagar o compartilhamento que já havia.
pub fn apply_share(share: &UserShare, old_name: Option<&str>) -> Result<(), String> {
    validate_share_name(&share.name)?;
    let acl = build_acl(&share.acl);
    let guest = if share.guest_ok {
        "guest_ok=y"
    } else {
        "guest_ok=n"
    };
    let args: [OsString; 6] = [
        "add".into(),
        share.name.trim().into(),
        share.path.as_os_str().to_owned(),
        share.comment.clone().into(),
        acl.into(),
        guest.into(),
    ];
    let refs: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_os_str()).collect();
    net(&refs)?;
    // O Samba guarda o nome em minúsculas: "Docs" → "docs" é o mesmo compartilhamento.
    if let Some(old) = old_name
        && old.to_lowercase() != share.name.trim().to_lowercase()
    {
        remove_share(old)?;
    }
    Ok(())
}

pub fn remove_share(name: &str) -> Result<(), String> {
    net(&["delete".as_ref(), name.as_ref()]).map(|_| ())
}

/// Usuários locais "humanos" (UID 1000..60000 com shell de login), como o Dolphin lista.
pub fn local_users() -> Vec<String> {
    let text = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let mut users: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            let shell = f.get(6).copied().unwrap_or("");
            ((1000..60000).contains(&uid)
                && !shell.ends_with("nologin")
                && !shell.ends_with("false"))
            .then(|| f[0].to_string())
        })
        .collect();
    users.sort();
    users.dedup();
    users
}

pub fn current_user() -> String {
    std::env::var("USER")
        .ok()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| {
            let uid = unsafe { libc::getuid() };
            std::fs::read_to_string("/etc/passwd")
                .unwrap_or_default()
                .lines()
                .find_map(|l| {
                    let f: Vec<&str> = l.split(':').collect();
                    (f.get(2)?.parse::<u32>().ok()? == uid).then(|| f[0].to_string())
                })
                .unwrap_or_default()
        })
}

/// Como o Dolphin: a pasta precisa de `o+rx` e cada pasta acima dela de `o+x`.
pub fn permission_issues(path: &Path) -> Vec<PermissionIssue> {
    let uid = unsafe { libc::getuid() };
    let mut out = Vec::new();
    let mut cur = Some(path);
    let mut first = true;
    while let Some(p) = cur {
        if let Ok(m) = std::fs::metadata(p) {
            let need = if first { 0o5 } else { 0o1 };
            let missing = need & !(m.permissions().mode() & 0o7);
            if missing != 0 {
                out.push(PermissionIssue {
                    path: p.to_path_buf(),
                    missing,
                    owned_by_me: m.uid() == uid,
                });
            }
        }
        first = false;
        cur = p.parent();
    }
    out
}

/// Aplica as permissões que faltam: direto nas pastas do usuário, com `pkexec chmod` em lote nas outras.
pub fn fix_permissions(issues: &[PermissionIssue]) -> Result<(), String> {
    let mut need_rx: Vec<&Path> = Vec::new();
    let mut need_x: Vec<&Path> = Vec::new();
    for i in issues {
        if i.owned_by_me {
            let m = std::fs::metadata(&i.path).map_err(|e| format!("{}: {e}", i.path.display()))?;
            let mut perm = m.permissions();
            perm.set_mode(perm.mode() | i.missing);
            std::fs::set_permissions(&i.path, perm)
                .map_err(|e| format!("{}: {e}", i.path.display()))?;
        } else if i.missing & 0o4 != 0 {
            need_rx.push(&i.path);
        } else {
            need_x.push(&i.path);
        }
    }
    for (spec, paths) in [("o+rx", need_rx), ("o+x", need_x)] {
        if paths.is_empty() {
            continue;
        }
        let mut root_args: Vec<OsString> = Vec::with_capacity(3 + paths.len());
        root_args.extend(["chmod".into(), spec.into(), "--".into()]);
        root_args.extend(paths.into_iter().map(|p| p.as_os_str().to_owned()));
        super::elevation::run_pkexec(
            &root_args,
            None,
            t!("corrigir permissões", "fix permissions"),
        )?;
    }
    Ok(())
}

/// Define (ou cria) a senha do usuário no Samba: `pkexec smbpasswd -a -s usuário`.
pub fn set_samba_password(user: &str, password: &str) -> Result<(), String> {
    if password.contains('\n') {
        return Err(t!(
            "A senha não pode ter quebra de linha.",
            "The password cannot contain a line break."
        )
        .into());
    }
    let input = format!("{password}\n{password}\n");
    let args: [OsString; 4] = ["smbpasswd".into(), "-a".into(), "-s".into(), user.into()];
    super::elevation::run_pkexec(
        &args,
        Some(input.as_bytes()),
        t!("definir a senha do Samba", "set the Samba password"),
    )
}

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

/// Situação do Samba para o diálogo "Status do Samba": (rótulo, valor, ok?).
pub fn samba_status() -> Vec<(String, String, bool)> {
    let mut rows = Vec::new();
    let installed = crate::platform::tools::has_command("net");
    rows.push((
        t!("Samba instalado", "Samba installed").into(),
        if installed {
            t!("Sim", "Yes")
        } else {
            t!(
                "Não (instale o pacote samba)",
                "No (install the samba package)"
            )
        }
        .into(),
        installed,
    ));
    let smb_state = super::samba_setup::smb_state();
    let nmb_state = super::samba_setup::service_state(&["nmb", "nmbd"]);
    for (label, st, optional) in [
        (
            t!("Serviço de arquivos (smb/smbd)", "File service (smb/smbd)"),
            smb_state,
            false,
        ),
        (
            t!("Nomes NetBIOS (nmb/nmbd)", "NetBIOS names (nmb/nmbd)"),
            nmb_state,
            true,
        ),
    ] {
        let ok = st == "active";
        let txt = match st.as_str() {
            "active" => t!("Em execução", "Running").to_string(),
            "" => t!("Desconhecido", "Unknown").to_string(),
            other => tf!("Parado ({other})", "Stopped ({other})"),
        };
        rows.push((label.into(), txt, ok || optional));
    }
    let writable = super::samba_setup::can_create_shares();
    rows.push((
        t!("Permissão para compartilhar", "Permission to share").into(),
        if writable {
            t!("Sim", "Yes").into()
        } else {
            t!(
                "Não: use “Preparar agora” na aba Compartilhar",
                "No: use “Prepare now” on the Share tab"
            )
            .into()
        },
        writable,
    ));
    if let Some(value) = super::samba_setup::testparm_value("usershare allow guests") {
        let ok = value.eq_ignore_ascii_case("yes");
        rows.push((
            t!(
                "Convidados permitidos (smb.conf)",
                "Guests allowed (smb.conf)"
            )
            .into(),
            if ok {
                t!("Sim", "Yes")
            } else {
                t!(
                    "Não (usershare allow guests = no)",
                    "No (usershare allow guests = no)"
                )
            }
            .into(),
            true,
        ));
    }
    match list_shares() {
        Ok(s) => rows.push((
            t!("Compartilhamentos de usuário", "User shares").into(),
            format!(
                "{} ({})",
                s.len(),
                s.iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            true,
        )),
        Err(e) => rows.push((
            t!("Compartilhamentos de usuário", "User shares").into(),
            e,
            false,
        )),
    }
    rows
}

/// Conexões ativas (`pkexec smbstatus --shares`), pois o smbstatus só roda como root.
pub fn samba_connections() -> Result<String, String> {
    let out = super::elevation::run_pkexec_output(
        &["smbstatus".into(), "--shares".into()],
        None,
        "smbstatus",
    )?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = "[Arquivos]\npath=/home/germano/Documentos/Arquivos\ncomment=\nusershare_acl=Everyone:R,MEUPC\\germano:F,\nguest_ok=n\n\n[Fotos]\npath=/srv/fotos\ncomment=Família\nusershare_acl=Everyone:D,\nguest_ok=y\n";

    #[test]
    fn interpreta_net_usershare_info() {
        let s = parse_usershare_info(INFO);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "Arquivos");
        assert_eq!(
            s[0].path,
            PathBuf::from("/home/germano/Documentos/Arquivos")
        );
        assert_eq!(
            s[0].acl,
            vec![
                ("Everyone".into(), ShareAccess::Read),
                ("germano".into(), ShareAccess::Full)
            ]
        );
        assert!(!s[0].guest_ok);
        assert_eq!(s[1].comment, "Família");
        assert!(s[1].guest_ok);
        assert_eq!(s[1].acl, vec![("Everyone".into(), ShareAccess::Deny)]);
    }

    #[test]
    fn monta_acl_com_negacoes_primeiro() {
        let acl = vec![
            ("Everyone".to_string(), ShareAccess::Read),
            ("maria".to_string(), ShareAccess::None),
            ("joao".to_string(), ShareAccess::Deny),
            ("germano".to_string(), ShareAccess::Full),
        ];
        assert_eq!(build_acl(&acl), "joao:D,Everyone:R,germano:F");
        assert_eq!(build_acl(&[]), "Everyone:R");
    }

    #[test]
    fn valida_nome() {
        assert!(validate_share_name("Arquivos").is_ok());
        assert!(validate_share_name("Meus arquivos").is_ok());
        assert!(validate_share_name("").is_err());
        assert!(validate_share_name("a/b").is_err());
        assert!(validate_share_name("global").is_err());
        assert!(validate_share_name(&"x".repeat(81)).is_err());
    }

    #[test]
    fn permissoes_de_outros() {
        let dir = std::env::temp_dir().join(format!("gt-share-perm-{}", std::process::id()));
        let sub = dir.join("pasta");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).unwrap();
        let issues = permission_issues(&sub);
        assert!(
            issues
                .iter()
                .any(|i| i.path == sub && i.missing == 0o5 && i.owned_by_me)
        );
        assert!(issues.iter().any(|i| i.path == dir && i.missing == 0o1));
        let mine: Vec<_> = issues
            .into_iter()
            .filter(|i| i.path.starts_with(&dir))
            .collect();
        fix_permissions(&mine).unwrap();
        assert!(
            permission_issues(&sub)
                .iter()
                .all(|i| !i.path.starts_with(&dir))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
