//! Compartilhamento de pastas na rede local via Samba "usershares" (`net usershare`), o mesmo
//! mecanismo da aba Compartilhar do Dolphin. Não precisa de root para criar/alterar/remover
//! compartilhamentos do próprio usuário (basta estar no grupo `sambashare`); root só para a
//! senha do Samba (`smbpasswd -a`) e para corrigir permissões de pastas de outros donos.
mod access;
mod setup;
mod status;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub use self::access::{
    current_user, fix_permissions, local_users, permission_issues, set_samba_password,
};
pub use self::setup::{run_setup, setup_problems};
pub use self::status::{samba_connections, samba_status, share_addresses};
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

fn net(args: &[&OsStr]) -> Result<String, String> {
    let out = setup::run_net_usershare(args).map_err(|e| {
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
    let refs: Vec<&OsStr> = args.iter().map(|a| a.as_os_str()).collect();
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
}
