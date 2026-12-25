//! Unidades de disco no Linux: listar, montar, desbloquear e ejetar.
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::storage_parsers::{
    hidden_mount, parse_lsblk_json, parse_udisks_mount_output, parse_udisks_unlock_output,
    unescape_mount_path,
};
use crate::platform::types::StorageVolume;

pub fn storage_state_signature() -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        mounts.hash(&mut hasher);
    }
    if let Ok(parts) = fs::read_to_string("/proc/partitions") {
        parts.hash(&mut hasher);
    }
    hasher.finish()
}

pub fn list_storage_volumes() -> Vec<StorageVolume> {
    let mut result = vec![StorageVolume {
        display_name: t!("Sistema de arquivos (/)", "File system (/)").to_string(),
        short_label: t!("Sistema de arquivos", "File system").to_string(),
        device_path: None,
        parent_disk: None,
        mount_point: Some(PathBuf::from("/")),
        fs_type: "root".to_string(),
        size_bytes: 0,
        is_removable: false,
        is_system_root: true,
        is_encrypted: false,
        tooltip: t!("Sistema de arquivos raiz (/)", "Root file system (/)").to_string(),
    }];

    let output = Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,PATH,PKNAME,LABEL,PARTLABEL,FSTYPE,PARTTYPE,SIZE,MOUNTPOINT,MOUNTPOINTS,RM,HOTPLUG,TRAN,TYPE,UUID",
        ])
        .stdin(Stdio::null())
        .output();

    let mut discovered = match output {
        Ok(out) if out.status.success() => {
            let raw = String::from_utf8_lossy(&out.stdout);
            parse_lsblk_json(&raw)
        }
        _ => fallback_mounted_local_volumes(),
    };

    discovered.sort_by(|a, b| {
        b.is_removable
            .cmp(&a.is_removable)
            .then_with(|| b.is_mounted().cmp(&a.is_mounted()))
            .then_with(|| crate::core::models::compare_ci(&a.short_label, &b.short_label))
    });

    result.extend(discovered);
    result
}

/// Campos usados por armazenamento e rede, sem alocar um vetor por montagem.
pub(super) fn mount_fields(line: &str) -> Option<(&str, &str, &str)> {
    let mut fields = line.split_whitespace();
    Some((fields.next()?, fields.next()?, fields.next()?))
}

/// Comparar st_dev pularia subvolumes Btrfs não montados, que são dados reais da pasta.
pub fn mount_points() -> HashSet<PathBuf> {
    // Com perda: um nome fora de UTF-8 invalida só a própria linha, não a tabela toda.
    fs::read("/proc/self/mountinfo")
        .map(|bytes| mount_point_set(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default()
}

/// Pontos de montagem do mountinfo, menos a pasta montada sobre si mesma (/nix/store no
/// NixOS, /usr no ostree): ali os dados são os da própria pasta e entram na conta.
fn mount_point_set(text: &str) -> HashSet<PathBuf> {
    let mounts: Vec<(&str, &str, &str, PathBuf, PathBuf)> = text
        .lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let (id, parent, dev) = (f.next()?, f.next()?, f.next()?);
            let root = PathBuf::from(unescape_mount_path(f.next()?));
            Some((
                id,
                parent,
                dev,
                root,
                PathBuf::from(unescape_mount_path(f.next()?)),
            ))
        })
        .collect();
    let by_id: HashMap<&str, usize> = mounts.iter().enumerate().map(|(i, m)| (m.0, i)).collect();
    mounts
        .iter()
        .filter(|(_, parent, dev, root, point)| {
            let Some(p) = by_id.get(parent).map(|&i| &mounts[i]) else {
                return true;
            };
            let self_bind = p.2 == *dev
                && point
                    .strip_prefix(&p.4)
                    .is_ok_and(|rel| p.3.join(rel) == *root);
            !self_bind
        })
        .map(|m| m.4.clone())
        .collect()
}

fn fallback_mounted_local_volumes() -> Vec<StorageVolume> {
    const IGNORED_FS: &[&str] = &[
        "proc",
        "sysfs",
        "devtmpfs",
        "devpts",
        "tmpfs",
        "cgroup",
        "cgroup2",
        "pstore",
        "efivarfs",
        "bpf",
        "autofs",
        "mqueue",
        "hugetlbfs",
        "debugfs",
        "tracefs",
        "securityfs",
        "configfs",
        "fusectl",
        "ramfs",
        "overlay",
        "squashfs",
        "rpc_pipefs",
        "binfmt_misc",
        "nsfs",
        "fuse.portal",
        "fuse.gvfsd-fuse",
    ];
    const REMOTE: &[&str] = &["fuse.kio-fuse", "cifs", "smb3", "nfs", "nfs4", "fuse.sshfs"];
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dev, raw, fs_type) in mounts.lines().filter_map(mount_fields) {
        if IGNORED_FS.contains(&fs_type) || REMOTE.contains(&fs_type) {
            continue;
        }
        let path = unescape_mount_path(raw);
        if hidden_mount(&path)
            || ["/proc", "/sys", "/dev", "/snap"]
                .iter()
                .any(|p| path.starts_with(p))
        {
            continue;
        }
        let mp = PathBuf::from(path);
        if !seen.insert(mp.clone()) || !mp.is_dir() {
            continue;
        }
        let label = crate::core::models::folder_display_name(&mp);
        let mp_raw = mp.to_string_lossy();
        let is_removable = mp_raw.starts_with("/run/media/") || mp_raw.starts_with("/media/");
        let tooltip = tf!(
            "{label}\n{fs_type}\nMontado em: {mp_raw}",
            "{label}\n{fs_type}\nMounted at: {mp_raw}"
        );
        out.push(StorageVolume {
            display_name: format!("{label} ({fs_type})"),
            short_label: label,
            device_path: dev.starts_with("/dev/").then(|| PathBuf::from(dev)),
            parent_disk: None,
            mount_point: Some(mp),
            fs_type: fs_type.to_string(),
            size_bytes: 0,
            is_removable,
            is_system_root: false,
            is_encrypted: false,
            tooltip,
        });
    }
    out
}

pub fn mount_block_device(device_path: &Path) -> Result<PathBuf, String> {
    if let Some(existing) = query_device_mountpoint(device_path) {
        return Ok(existing);
    }

    let output = Command::new("udisksctl")
        .arg("mount")
        .arg("-b")
        .arg(device_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            tf!(
                "Não foi possível executar `udisksctl` para montar {}: {err}\nInstale o pacote `udisks2`.", "Could not run `udisksctl` to mount {}: {err}\nInstall the `udisks2` package.",
                device_path.display()
            )
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if output.status.success() {
        if let Some(mp) = parse_udisks_mount_output(&stdout)
            && mp.is_dir()
        {
            return Ok(mp);
        }
        if let Some(mp) = query_device_mountpoint(device_path) {
            return Ok(mp);
        }
        return Err(tf!(
            "O dispositivo {} foi montado, mas o ponto de montagem não pôde ser determinado.",
            "The device {} was mounted, but the mount point could not be determined.",
            device_path.display()
        ));
    }

    if let Some(mp) = query_device_mountpoint(device_path) {
        return Ok(mp);
    }

    Err(humanize_udisks_error(device_path, &stderr))
}

pub fn unlock_and_mount_luks(device_path: &Path, passphrase: &str) -> Result<PathBuf, String> {
    let mut child = Command::new("udisksctl")
        .arg("unlock")
        .arg("-b")
        .arg(device_path)
        .args(["--key-file", "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            tf!(
                "Não foi possível iniciar `udisksctl unlock`: {err}",
                "Could not start `udisksctl unlock`: {err}"
            )
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(passphrase.as_bytes());
    }

    let output = child.wait_with_output().map_err(|err| {
        tf!(
            "Falha ao aguardar `udisksctl unlock`: {err}",
            "Failed to wait for `udisksctl unlock`: {err}"
        )
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(humanize_udisks_error(device_path, &stderr));
    }

    let unlocked = parse_udisks_unlock_output(&stdout)
        .or_else(|| query_luks_cleartext_device(device_path))
        .ok_or_else(|| {
            tf!(
                "Volume {} desbloqueado, mas não foi possível localizar o dispositivo mapeado.",
                "Volume {} unlocked, but the mapped device could not be found.",
                device_path.display()
            )
        })?;

    mount_block_device(&unlocked)
}

pub fn unmount_block_device(device_path: &Path) -> Result<(), String> {
    let output = Command::new("udisksctl")
        .arg("unmount")
        .arg("-b")
        .arg(device_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            tf!(
                "Não foi possível executar `udisksctl unmount`: {err}",
                "Could not run `udisksctl unmount`: {err}"
            )
        })?;

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(humanize_udisks_error(device_path, &stderr))
}

pub fn eject_block_device(device_path: &Path, parent_disk: Option<&Path>) -> Result<(), String> {
    let target_disk = parent_disk.unwrap_or(device_path);
    let volumes = list_storage_volumes();
    for vol in &volumes {
        if let Some(dev) = vol.device_path.as_deref() {
            let belongs = dev == device_path || vol.parent_disk.as_deref() == Some(target_disk);
            if belongs && vol.is_mounted() {
                unmount_block_device(dev)?;
            }
        }
    }

    let output = Command::new("udisksctl")
        .arg("power-off")
        .arg("-b")
        .arg(target_disk)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            tf!(
                "Não foi possível executar `udisksctl power-off`: {err}",
                "Could not run `udisksctl power-off`: {err}"
            )
        })?;

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.to_ascii_lowercase().contains("not supported") {
        return Ok(());
    }
    Err(humanize_udisks_error(target_disk, &stderr))
}

fn query_device_mountpoint(device_path: &Path) -> Option<PathBuf> {
    let out = Command::new("lsblk")
        .args(["-no", "MOUNTPOINT"])
        .arg(device_path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with('/'))
        .map(PathBuf::from)
}

fn query_luks_cleartext_device(device_path: &Path) -> Option<PathBuf> {
    let out = Command::new("lsblk")
        .args(["-nr", "-o", "PATH,TYPE"])
        .arg(device_path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.split_whitespace();
        let path = parts.next()?;
        let kind = parts.next().unwrap_or("");
        if kind == "crypt" && path.starts_with("/dev/") {
            return Some(PathBuf::from(path));
        }
    }
    None
}

fn humanize_udisks_error(device_path: &Path, stderr: &str) -> String {
    let trimmed = stderr.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("notauthorized") || lower.contains("dismissed") {
        return tf!(
            "Autenticação cancelada ou não autorizada para acessar {}.",
            "Authentication canceled or not authorized to access {}.",
            device_path.display()
        );
    }
    if lower.contains("target is busy") || lower.contains("busy") {
        return tf!(
            "A unidade {} está em uso por outro processo ou janela. Feche os arquivos abertos nela e tente novamente.",
            "The drive {} is in use by another process or window. Close the files open on it and try again.",
            device_path.display()
        );
    }
    if lower.contains("passphrase") || lower.contains("key") || lower.contains("failed to activate")
    {
        return tf!(
            "Senha incorreta ou falha ao desbloquear o volume criptografado {}.",
            "Wrong password or failed to unlock the encrypted volume {}.",
            device_path.display()
        );
    }
    if trimmed.is_empty() {
        tf!(
            "Não foi possível concluir a operação no dispositivo {}.",
            "Could not complete the operation on the device {}.",
            device_path.display()
        )
    } else {
        tf!(
            "Falha na operação com {}:\n{trimmed}",
            "Operation failed on {}:\n{trimmed}",
            device_path.display()
        )
    }
}

/// Completa uma unidade antes de mostrar as propriedades: a entrada da raiz vem com tipo "root"
/// e sem dispositivo, e o que falta está no /proc/mounts.
pub fn complete_volume(volume: &mut StorageVolume) {
    if let Some(mp) = volume.mount_point.clone()
        && (volume.fs_type.is_empty() || volume.fs_type == "root" || volume.device_path.is_none())
        && let Some((dev, fs)) = mount_entry(&mp)
    {
        if volume.fs_type.is_empty() || volume.fs_type == "root" {
            volume.fs_type = fs;
        }
        if volume.device_path.is_none() && dev.starts_with("/dev/") {
            volume.device_path = Some(PathBuf::from(dev));
        }
    }
}

/// (dispositivo, tipo) da última montagem em `mount_point`, lido de /proc/mounts.
fn mount_entry(mount_point: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string("/proc/mounts").ok()?;
    let want = mount_point.to_string_lossy();
    text.lines()
        .rev()
        .filter_map(mount_fields)
        .find_map(|(dev, mp, fs)| {
            (unescape_mount_path(mp) == want).then(|| (dev.to_owned(), fs.to_owned()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_points_skip_self_binds_and_keep_escaped_spaces() {
        let set = mount_point_set(concat!(
            "1 0 0:35 /@ / rw - btrfs /dev/a rw\n",
            "2 1 0:35 /@home /home rw - btrfs /dev/a rw\n",
            "3 1 0:35 /@/nix/store /nix/store ro - btrfs /dev/a rw\n",
            "4 1 0:35 /@/srv/dados /mnt/dados rw - btrfs /dev/a rw\n",
            "5 1 0:50 / /mnt/meu\\040nas rw - cifs //nas/a\\040b rw\n",
            "6 1 0:9 / /proc rw - proc proc rw\n\n",
        ));
        let mut got: Vec<_> = set.iter().map(|p| p.to_str().unwrap()).collect();
        got.sort();
        // /nix/store é a mesma pasta montada sobre si; /mnt/dados repetiria /srv/dados.
        assert_eq!(got, ["/", "/home", "/mnt/dados", "/mnt/meu nas", "/proc"]);
    }
}
