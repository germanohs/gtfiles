//! Leitura das saídas do `lsblk`, do `udisksctl` e dos caminhos de `/proc/mounts`.
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::slice;

use crate::core::models::format_size;
use crate::platform::types::StorageVolume;

const GPT_EFI_SYSTEM_PARTITION: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const GPT_MICROSOFT_RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";

#[derive(Debug, Deserialize)]
struct LsblkOutput {
    #[serde(default)]
    blockdevices: Vec<LsblkDevice>,
}

#[derive(Debug, Deserialize)]
struct LsblkDevice {
    name: String,
    path: Option<String>,
    pkname: Option<String>,
    label: Option<String>,
    partlabel: Option<String>,
    fstype: Option<String>,
    parttype: Option<String>,
    #[serde(default, deserialize_with = "deserialize_u64_opt")]
    size: u64,
    mountpoint: Option<String>,
    #[serde(default)]
    mountpoints: Vec<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_bool_flex")]
    rm: bool,
    #[serde(default, deserialize_with = "deserialize_bool_flex")]
    hotplug: bool,
    tran: Option<String>,
    #[serde(rename = "type")]
    dev_type: Option<String>,
    #[serde(default)]
    children: Vec<LsblkDevice>,
}

fn deserialize_u64_opt<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        Num(u64),
        Str(String),
        Null,
    }
    match Option::<NumOrStr>::deserialize(deserializer)? {
        Some(NumOrStr::Num(n)) => Ok(n),
        Some(NumOrStr::Str(s)) => Ok(s.trim().parse::<u64>().unwrap_or(0)),
        _ => Ok(0),
    }
}

fn deserialize_bool_flex<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrInt {
        Bool(bool),
        Int(u64),
        Str(String),
        Null,
    }
    match Option::<BoolOrInt>::deserialize(deserializer)? {
        Some(BoolOrInt::Bool(b)) => Ok(b),
        Some(BoolOrInt::Int(n)) => Ok(n != 0),
        Some(BoolOrInt::Str(s)) => Ok(matches!(s.trim(), "1" | "true" | "TRUE")),
        _ => Ok(false),
    }
}

impl LsblkDevice {
    fn is_removable(&self) -> bool {
        self.rm || self.hotplug || self.tran.as_deref().is_some_and(is_removable_transport)
    }

    fn file_system(&self) -> &str {
        self.fstype.as_deref().unwrap_or("").trim()
    }

    /// Tem arquivos do usuário: não é área de troca, parte de outro volume nem partição do sistema.
    fn holds_files(&self) -> bool {
        let part_type = self.parttype.as_deref().unwrap_or("");
        !matches!(
            self.file_system(),
            "" | "swap" | "linux_raid_member" | "LVM2_member" | "squashfs"
        ) && !part_type.eq_ignore_ascii_case(GPT_EFI_SYSTEM_PARTITION)
            && !part_type.eq_ignore_ascii_case(GPT_MICROSOFT_RESERVED)
    }

    fn mounts(&self) -> impl Iterator<Item = &str> {
        // Versões antigas do lsblk só informam o primeiro ponto de montagem.
        let mounts = if self.mountpoints.is_empty() {
            slice::from_ref(&self.mountpoint)
        } else {
            &self.mountpoints
        };
        mounts
            .iter()
            .flatten()
            .map(String::as_str)
            .filter(|mount| !mount.is_empty())
    }

    fn device_path(&self) -> PathBuf {
        match self.path.as_deref() {
            Some(path) if !path.is_empty() => path.into(),
            _ => format!("/dev/{}", self.name).into(),
        }
    }

    /// O rótulo do volume ou da partição, a pasta em que está montado ou o nome do dispositivo.
    fn best_label(&self) -> &str {
        fn filled(label: &Option<String>) -> Option<&str> {
            label.as_deref().map(str::trim).filter(|s| !s.is_empty())
        }
        filled(&self.label)
            .or_else(|| filled(&self.partlabel).filter(|s| !is_generic_partlabel(s)))
            .or_else(|| Path::new(self.mounts().next()?).file_name()?.to_str())
            .unwrap_or(&self.name)
    }

    fn volume(&self, is_removable: bool, disk: Option<&str>) -> StorageVolume {
        let device_path = self.device_path();
        let mount_point = self.mounts().next().map(PathBuf::from);
        let short_label = self.best_label().to_string();
        let fs_type = self.file_system().to_string();
        let is_encrypted = fs_type == "crypto_LUKS";
        let size = if self.size > 0 {
            format!(" · {}", format_size(self.size))
        } else {
            String::new()
        };
        let locked = if is_encrypted && mount_point.is_none() {
            " (LUKS)"
        } else {
            ""
        };
        let status = match (&mount_point, is_encrypted) {
            (Some(mp), _) => tf!("Montado em: {}", "Mounted at: {}", mp.display()),
            (None, true) => t!(
                "Volume criptografado (LUKS) — clique para desbloquear e montar",
                "Encrypted volume (LUKS) — click to unlock and mount"
            )
            .into(),
            (None, false) => t!(
                "Não montado — clique para montar",
                "Not mounted — click to mount"
            )
            .into(),
        };
        let kind = if is_removable {
            t!("Dispositivo removível / USB", "Removable device / USB")
        } else {
            t!("Disco / partição local", "Local disk / partition")
        };
        let tooltip = tf!(
            "{short_label}\n{kind} · {fs_type}{size}\nDispositivo: {}\n{status}",
            "{short_label}\n{kind} · {fs_type}{size}\nDevice: {}\n{status}",
            device_path.display()
        );
        StorageVolume {
            display_name: format!("{short_label}{size}{locked}"),
            short_label,
            device_path: Some(device_path),
            parent_disk: disk
                .or(self.pkname.as_deref())
                .filter(|disk| !disk.is_empty())
                .map(|disk| format!("/dev/{disk}").into()),
            mount_point,
            fs_type,
            size_bytes: self.size,
            is_removable,
            is_system_root: false,
            is_encrypted,
            tooltip,
        }
    }
}

pub fn parse_lsblk_json(raw: &str) -> Vec<StorageVolume> {
    let Ok(parsed) = serde_json::from_str::<LsblkOutput>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for dev in &parsed.blockdevices {
        collect_volumes(dev, false, Some(&dev.name), &mut seen, &mut out);
    }
    out
}

fn is_removable_transport(tran: &str) -> bool {
    matches!(
        tran.to_ascii_lowercase().as_str(),
        "usb" | "mmc" | "sd" | "firewire" | "ieee1394"
    )
}

/// Os volumes de um dispositivo e dos que ficam dentro dele (partições, LUKS, LVM).
fn collect_volumes(
    dev: &LsblkDevice,
    inherited_removable: bool,
    parent_disk: Option<&str>,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<StorageVolume>,
) {
    let kind = dev.dev_type.as_deref().unwrap_or("");
    if matches!(kind, "loop" | "zram" | "rom") {
        return;
    }
    let is_removable = inherited_removable || dev.is_removable();
    let disk = if kind == "disk" {
        Some(dev.name.as_str())
    } else {
        parent_disk
    };
    if !dev.children.is_empty() {
        let before = out.len();
        for child in &dev.children {
            collect_volumes(child, is_removable, disk, seen, out);
        }
        if kind == "disk" || out.len() > before {
            return;
        }
    }
    if dev.holds_files() && !dev.mounts().any(hidden_mount) && seen.insert(dev.device_path()) {
        out.push(dev.volume(is_removable, disk));
    }
}

fn is_generic_partlabel(label: &str) -> bool {
    matches!(
        label.to_ascii_lowercase().as_str(),
        "basic data partition"
            | "microsoft basic data"
            | "linux filesystem"
            | "primary"
            | "efi system partition"
    )
}

pub fn parse_udisks_mount_output(stdout: &str) -> Option<PathBuf> {
    for line in stdout.lines() {
        for sep in [" at ", " em "] {
            if let Some((_, rest)) = line.rsplit_once(sep) {
                let candidate = rest.trim().trim_end_matches('.');
                if candidate.starts_with('/') {
                    return Some(PathBuf::from(candidate));
                }
            }
        }
    }
    None
}

pub fn parse_udisks_unlock_output(stdout: &str) -> Option<PathBuf> {
    for line in stdout.lines() {
        if let Some(idx) = line.rfind("/dev/") {
            let candidate = line[idx..].trim().trim_end_matches('.');
            if candidate.len() > 5 {
                return Some(PathBuf::from(candidate));
            }
        }
    }
    None
}

pub(super) fn hidden_mount(path: &str) -> bool {
    matches!(path, "/" | "/boot" | "/boot/efi" | "/efi" | "[SWAP]")
        || path.starts_with("/var/")
        || path.starts_with("/snap/")
        || path.starts_with("/home")
        || path.starts_with("/tmp")
}

pub(super) fn unescape_mount_path(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_owned();
    }
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
