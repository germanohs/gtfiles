use crate::core::models::format_size;
use crate::platform::types::StorageVolume;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::PathBuf;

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

pub fn parse_lsblk_json(raw: &str) -> Vec<StorageVolume> {
    let Ok(parsed) = serde_json::from_str::<LsblkOutput>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen_devs = HashSet::new();
    for dev in &parsed.blockdevices {
        let disk_removable =
            dev.rm || dev.hotplug || dev.tran.as_deref().is_some_and(is_removable_transport);
        let disk_name = dev.name.as_str();
        collect_lsblk_device(
            dev,
            disk_removable,
            Some(disk_name),
            &mut seen_devs,
            &mut out,
        );
    }
    out
}

fn is_removable_transport(tran: &str) -> bool {
    matches!(
        tran.to_ascii_lowercase().as_str(),
        "usb" | "mmc" | "sd" | "firewire" | "ieee1394"
    )
}

fn collect_lsblk_device(
    dev: &LsblkDevice,
    inherited_removable: bool,
    parent_disk_name: Option<&str>,
    seen_devs: &mut HashSet<String>,
    out: &mut Vec<StorageVolume>,
) {
    let is_removable = inherited_removable
        || dev.rm
        || dev.hotplug
        || dev.tran.as_deref().is_some_and(is_removable_transport);
    let dev_type = dev.dev_type.as_deref().unwrap_or("");
    let current_disk = if dev_type == "disk" {
        Some(dev.name.as_str())
    } else {
        parent_disk_name
    };

    if matches!(dev_type, "loop" | "zram" | "rom") {
        return;
    }

    if !dev.children.is_empty() {
        let mut child_has_mountable = false;
        for ch in &dev.children {
            let before = out.len();
            collect_lsblk_device(ch, is_removable, current_disk, seen_devs, out);
            if out.len() > before {
                child_has_mountable = true;
            }
        }
        if dev_type == "disk" || child_has_mountable {
            return;
        }
    }

    let fstype = dev.fstype.as_deref().unwrap_or("").trim();
    if fstype.is_empty()
        || matches!(
            fstype,
            "swap" | "linux_raid_member" | "LVM2_member" | "squashfs"
        )
    {
        return;
    }

    if let Some(pt) = dev.parttype.as_deref() {
        let ptl = pt.to_ascii_lowercase();
        if ptl == GPT_EFI_SYSTEM_PARTITION || ptl == GPT_MICROSOFT_RESERVED {
            return;
        }
    }

    let all_mounts: Vec<String> = if !dev.mountpoints.is_empty() {
        dev.mountpoints
            .iter()
            .flatten()
            .filter(|m| !m.is_empty())
            .cloned()
            .collect()
    } else {
        dev.mountpoint
            .iter()
            .filter(|m| !m.is_empty())
            .cloned()
            .collect()
    };

    if all_mounts.iter().any(|m| hidden_mount(m)) {
        return;
    }

    let dev_path = dev
        .path
        .as_deref()
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/dev/{}", dev.name)));

    let key = dev_path.to_string_lossy().into_owned();
    if !seen_devs.insert(key) {
        return;
    }

    let is_encrypted = fstype == "crypto_LUKS";
    let mount_point = all_mounts.into_iter().next().map(PathBuf::from);

    let best_label = dev
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            dev.partlabel
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !is_generic_partlabel(s))
        })
        .or_else(|| {
            mount_point
                .as_ref()
                .and_then(|mp| mp.file_name())
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(&dev.name)
        .to_string();

    let size_txt = if dev.size > 0 {
        format_size(dev.size)
    } else {
        String::new()
    };

    let display_name = match (&mount_point, is_encrypted, size_txt.is_empty()) {
        (None, true, false) => format!("{best_label} · {size_txt} (LUKS)"),
        (None, true, true) => format!("{best_label} (LUKS)"),
        (_, _, false) => format!("{best_label} · {size_txt}"),
        (_, _, true) => best_label.clone(),
    };

    let parent_disk = current_disk
        .or(dev.pkname.as_deref())
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(format!("/dev/{p}")));

    let status_line = match (&mount_point, is_encrypted) {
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
    let kind_line = if is_removable {
        t!("Dispositivo removível / USB", "Removable device / USB")
    } else {
        t!("Disco / partição local", "Local disk / partition")
    };
    let tooltip = if size_txt.is_empty() {
        tf!(
            "{best_label}\n{kind_line} · {fstype}\nDispositivo: {}\n{status_line}",
            "{best_label}\n{kind_line} · {fstype}\nDevice: {}\n{status_line}",
            dev_path.display()
        )
    } else {
        tf!(
            "{best_label}\n{kind_line} · {fstype} · {size_txt}\nDispositivo: {}\n{status_line}",
            "{best_label}\n{kind_line} · {fstype} · {size_txt}\nDevice: {}\n{status_line}",
            dev_path.display()
        )
    };

    out.push(StorageVolume {
        display_name,
        short_label: best_label,
        device_path: Some(dev_path),
        parent_disk,
        mount_point,
        fs_type: fstype.to_string(),
        size_bytes: dev.size,
        is_removable,
        is_system_root: false,
        is_encrypted,
        tooltip,
    });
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
