//! Preparação automática do Samba para os compartilhamentos de usuário: verifica o que falta
//! (pacote, smb.conf, pasta dos usershares, grupo, serviço) e resolve tudo de uma vez, com uma
//! única autenticação de administrador. Também contorna o grupo recém-adicionado que ainda não
//! vale na sessão atual, para não exigir novo login.
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use super::current_user;
use crate::platform::linux::elevation;
use crate::platform::linux::fs_ops::effective_uid;
use crate::platform::tools::has_command;

/// Pasta padrão dos usershares quando o smb.conf não define outra.
const DEFAULT_USERSHARE_DIR: &str = "/var/lib/samba/usershares";
/// Grupo padrão de quem pode criar compartilhamentos.
const DEFAULT_GROUP: &str = "sambashare";
/// Pasta dos usershares: fixa (sticky) e gravável pelo grupo.
const USERSHARE_DIR_MODE: u32 = 0o1070;
/// Variável de ambiente que leva os argumentos do `net` através do `newgrp`.
const NET_ARGS_ENV: &str = "GT_NET_ARGS";
/// Linha entregue ao shell aberto pelo `newgrp`. Só usa aspas simples e duplas, que valem igual
/// em sh, bash, zsh e fish; os argumentos vão pela variável de ambiente, já citados para o sh.
const NEWGRP_LINE: &[u8] = b"exec /bin/sh -c 'eval \"exec net usershare $GT_NET_ARGS\"'\n";

/// Roda como root (via pkexec), com o nome do usuário em `$1` e, em `$2`, a mensagem de
/// gerenciador de pacotes desconhecido (já na língua da interface). Cada passo só age se faltar algo.
const SETUP_SCRIPT: &str = r#"set -eu
user="$1"
conf=/etc/samba/smb.conf
have() { command -v "$1" >/dev/null 2>&1; }

if ! have smbd || ! have net || ! have testparm; then
    if have pacman; then pacman -S --noconfirm --needed samba
    elif have apt-get; then DEBIAN_FRONTEND=noninteractive apt-get install -y samba
    elif have dnf; then dnf install -y samba
    elif have zypper; then zypper --non-interactive install samba
    else
        echo "$2" >&2
        exit 1
    fi
fi

mkdir -p /etc/samba
if [ ! -s "$conf" ]; then
    printf '%s\n' '[global]' \
        '   workgroup = WORKGROUP' \
        '   server role = standalone server' \
        '   map to guest = Bad User' \
        '   usershare path = /var/lib/samba/usershares' \
        '   usershare max shares = 100' \
        '   usershare allow guests = yes' \
        '   usershare owner only = yes' > "$conf"
fi

max=$(testparm -s --parameter-name='usershare max shares' "$conf" 2>/dev/null || true)
case "$max" in
    ''|0)
        cp -p "$conf" "$conf.gt-bak"
        sed -i '/^[[:space:]]*usershare max shares[[:space:]]*=/Id' "$conf"
        if grep -qi '^[[:space:]]*\[global\]' "$conf"; then
            sed -i '0,/^[[:space:]]*\[[Gg][Ll][Oo][Bb][Aa][Ll]\]/s//&\n   usershare max shares = 100/' "$conf"
        else
            printf '%s\n' '[global]' '   usershare max shares = 100' | cat - "$conf.gt-bak" > "$conf"
        fi
        ;;
esac

dir=$(testparm -s --parameter-name='usershare path' "$conf" 2>/dev/null || true)
[ -n "$dir" ] || dir=/var/lib/samba/usershares

group=sambashare
if [ -d "$dir" ]; then
    g=$(stat -c %G "$dir")
    if [ "$g" != root ] && [ "$g" != UNKNOWN ]; then group=$g; fi
fi
getent group "$group" >/dev/null || groupadd -r "$group"
mkdir -p "$dir"
chown root:"$group" "$dir"
chmod 1770 "$dir"
if ! id -nG "$user" | tr ' ' '\n' | grep -qx "$group"; then
    gpasswd -a "$user" "$group" >/dev/null
fi

if have systemctl; then
    for s in smb smbd; do
        if systemctl list-unit-files "$s.service" 2>/dev/null | grep -q "^$s\.service"; then
            systemctl enable --now "$s"
            systemctl reload "$s" 2>/dev/null || true
            break
        fi
    done
    for s in nmb nmbd; do
        if systemctl list-unit-files "$s.service" 2>/dev/null | grep -q "^$s\.service"; then
            systemctl enable --now "$s" || true
            break
        fi
    done
fi

if have firewall-cmd && firewall-cmd --state >/dev/null 2>&1; then
    firewall-cmd --quiet --permanent --add-service=samba || true
    firewall-cmd --quiet --reload || true
elif have ufw && ufw status 2>/dev/null | grep -q '^Status: active'; then
    ufw allow 137,138/udp >/dev/null || true
    ufw allow 139,445/tcp >/dev/null || true
fi
"#;

pub(super) fn testparm_value(name: &str) -> Option<String> {
    let out = Command::new("testparm")
        .arg("-s")
        .arg(format!("--parameter-name={name}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty()).then_some(v)
}

/// Pasta onde o Samba guarda os compartilhamentos de usuário (`usershare path` do smb.conf).
pub fn usershare_dir() -> PathBuf {
    testparm_value("usershare path")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_USERSHARE_DIR))
}

/// Grupos do processo atual (os que valem nesta sessão).
fn session_gids() -> Vec<u32> {
    // SAFETY: a chamada não recebe nada e nunca falha.
    let mut gids = vec![unsafe { libc::getegid() }];
    // SAFETY: com tamanho zero o kernel só informa quantos grupos há.
    let n = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if n > 0 {
        let mut buf = vec![0 as libc::gid_t; n as usize];
        // SAFETY: `buf` tem lugar para os `n` grupos informados.
        let got = unsafe { libc::getgroups(n, buf.as_mut_ptr()) };
        if got > 0 {
            buf.truncate(got as usize);
            gids.extend(buf);
        }
    }
    gids
}

/// Linha de `/etc/group` que casa com `pick`: (nome, gid, o usuário é membro?).
fn group_entry(user: &str, pick: impl Fn(&str, u32) -> bool) -> Option<(String, u32, bool)> {
    let text = std::fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        let gid: u32 = f.get(2)?.parse().ok()?;
        pick(f[0], gid).then(|| {
            (
                f[0].to_string(),
                gid,
                f.get(3)
                    .is_some_and(|m| m.split(',').any(|u| u.trim() == user)),
            )
        })
    })
}

/// A pasta dos usershares está como o Samba exige? Devolve o gid do grupo dono.
fn usershare_dir_gid(dir: &Path) -> Option<u32> {
    let m = std::fs::metadata(dir).ok()?;
    (m.is_dir()
        && m.gid() != 0
        && m.permissions().mode() & USERSHARE_DIR_MODE == USERSHARE_DIR_MODE)
        .then(|| m.gid())
}

/// Grupo que o usuário já tem no sistema mas ainda não nesta sessão (foi adicionado depois do
/// login). Com ele o `net` roda via `newgrp`, sem precisar sair e entrar de novo.
fn pending_group(user: &str) -> Option<String> {
    if effective_uid() == 0 {
        return None;
    }
    let gid = usershare_dir_gid(&usershare_dir())?;
    if session_gids().contains(&gid) {
        return None;
    }
    let (name, _, member) = group_entry(user, |_, g| g == gid)?;
    (member && has_command("newgrp")).then_some(name)
}

/// Argumentos citados para o `sh` (aspas simples), preservando bytes que não são UTF-8.
fn sh_quote_args(args: &[&OsStr]) -> OsString {
    let mut out: Vec<u8> = Vec::new();
    for a in args {
        if !out.is_empty() {
            out.push(b' ');
        }
        out.push(b'\'');
        for &b in a.as_bytes() {
            if b == b'\'' {
                out.extend_from_slice(b"'\\''");
            } else {
                out.push(b);
            }
        }
        out.push(b'\'');
    }
    OsString::from_vec(out)
}

/// Executa `net usershare <args>`, pelo `newgrp` quando o grupo ainda não vale na sessão.
pub(super) fn run_net_usershare(args: &[&OsStr]) -> std::io::Result<Output> {
    let Some(group) = pending_group(&current_user()) else {
        return Command::new("net")
            .arg("usershare")
            .args(args)
            .stdin(Stdio::null())
            .output();
    };
    let mut child = Command::new("newgrp")
        .arg(group)
        .env(NET_ARGS_ENV, sh_quote_args(args))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        pipe.write_all(NEWGRP_LINE)?;
    }
    child.wait_with_output()
}

/// O usuário consegue criar compartilhamentos agora (pelo grupo da sessão ou via `newgrp`)?
pub(super) fn can_create_shares() -> bool {
    let user = current_user();
    usershare_dir_gid(&usershare_dir()).is_some_and(|gid| session_gids().contains(&gid))
        || pending_group(&user).is_some()
}

pub(super) fn service_state(names: &[&str]) -> String {
    let Ok(out) = Command::new("systemctl")
        .arg("is-active")
        .args(names)
        .stdin(Stdio::null())
        .output()
    else {
        return String::new();
    };
    let states = String::from_utf8_lossy(&out.stdout);
    if states.lines().any(|s| s == "active") {
        "active".to_owned()
    } else {
        states.lines().next().unwrap_or_default().to_owned()
    }
}

pub(super) fn smb_state() -> String {
    service_state(&["smb", "smbd"])
}

/// O que falta neste computador para compartilhar pastas; vazio quando está tudo pronto.
/// Cada item é uma frase curta do que `run_setup` vai fazer.
pub fn setup_problems() -> Vec<String> {
    let mut out = Vec::new();
    if !(has_command("net") && has_command("smbd") && has_command("testparm")) {
        out.push(t!("instalar o Samba", "install Samba").to_string());
        out.push(
            t!(
                "ativar os compartilhamentos de usuário e iniciar o serviço",
                "enable user shares and start the service"
            )
            .to_string(),
        );
        return out;
    }
    if testparm_value("usershare max shares")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0)
        == 0
    {
        out.push(
            t!(
                "ativar os compartilhamentos de usuário no smb.conf",
                "enable user shares in smb.conf"
            )
            .to_string(),
        );
    }
    let user = current_user();
    let dir = usershare_dir();
    let member = match usershare_dir_gid(&dir) {
        Some(gid) => {
            session_gids().contains(&gid)
                || group_entry(&user, |_, g| g == gid).is_some_and(|g| g.2)
        }
        None => {
            out.push(tf!(
                "criar a pasta {}",
                "create the folder {}",
                dir.display()
            ));
            group_entry(&user, |n, _| n == DEFAULT_GROUP).is_some_and(|g| g.2)
        }
    };
    if !member {
        out.push(tf!(
            "adicionar {user} ao grupo que pode compartilhar",
            "add {user} to the group allowed to share"
        ));
    }
    if smb_state() != "active" {
        out.push(
            t!(
                "iniciar o serviço de arquivos do Samba",
                "start the Samba file service"
            )
            .to_string(),
        );
    }
    out
}

/// Instala e configura tudo o que `setup_problems` apontou, com uma única autenticação de
/// administrador; também libera o Samba no firewall (firewalld ou ufw), se houver um ativo.
pub fn run_setup() -> Result<(), String> {
    let user = current_user();
    let valid = !user.is_empty()
        && !user.starts_with('-')
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !valid {
        return Err(tf!(
            "Nome de usuário inesperado: “{user}”.",
            "Unexpected username: “{user}”."
        ));
    }
    let no_pm = t!(
        "Gerenciador de pacotes não reconhecido: instale o pacote samba manualmente.",
        "Unrecognized package manager: install the samba package manually."
    );
    let args: [OsString; 6] = [
        "sh".into(),
        "-c".into(),
        SETUP_SCRIPT.into(),
        "gt-samba-setup".into(),
        user.into(),
        no_pm.into(),
    ];
    elevation::run_pkexec(
        &args,
        None,
        t!(
            "preparar o compartilhamento de pastas",
            "set up folder sharing"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cita_argumentos_para_o_sh() {
        let args: [&OsStr; 3] = ["add".as_ref(), "Minha pasta".as_ref(), "it's".as_ref()];
        assert_eq!(
            sh_quote_args(&args),
            OsString::from("'add' 'Minha pasta' 'it'\\''s'")
        );
    }

    #[test]
    fn script_de_preparo_tem_sintaxe_valida() {
        let ok = Command::new("sh")
            .args(["-n", "-c", SETUP_SCRIPT])
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok);
    }
}
