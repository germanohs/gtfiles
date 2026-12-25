//! Quem pode entrar: usuários locais, permissões das pastas e a senha do Samba.
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use crate::platform::linux::elevation;
use crate::platform::types::PermissionIssue;

/// Usuários locais "humanos" (UID 1000..60000 com shell de login), como o Dolphin lista.
pub fn local_users() -> Vec<String> {
    let text = fs::read_to_string("/etc/passwd").unwrap_or_default();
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
            // SAFETY: a chamada não recebe nada e nunca falha.
            let uid = unsafe { libc::getuid() };
            fs::read_to_string("/etc/passwd")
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
    // SAFETY: a chamada não recebe nada e nunca falha.
    let uid = unsafe { libc::getuid() };
    let mut out = Vec::new();
    let mut cur = Some(path);
    let mut first = true;
    while let Some(p) = cur {
        if let Ok(m) = fs::metadata(p) {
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
            let m = fs::metadata(&i.path).map_err(|e| format!("{}: {e}", i.path.display()))?;
            let mut perm = m.permissions();
            perm.set_mode(perm.mode() | i.missing);
            fs::set_permissions(&i.path, perm).map_err(|e| format!("{}: {e}", i.path.display()))?;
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
        elevation::run_pkexec(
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
    elevation::run_pkexec(
        &args,
        Some(input.as_bytes()),
        t!("definir a senha do Samba", "set the Samba password"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissoes_de_outros() {
        let dir = std::env::temp_dir().join(format!("gt-share-perm-{}", std::process::id()));
        let sub = dir.join("pasta");
        fs::create_dir_all(&sub).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o700)).unwrap();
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
        fs::remove_dir_all(&dir).unwrap();
    }
}
