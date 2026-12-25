//! Volumes apresentados no Finder. A tabela do kernel inclui também as
//! montagens internas do APFS, que não devem aparecer na barra lateral.
use std::collections::HashSet;
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use crate::platform::StorageVolume;

pub(super) struct Mount {
    pub point: PathBuf,
    pub source: String,
    pub fs_type: String,
    pub network: bool,
    size: u64,
}

impl Mount {
    pub fn name(&self) -> String {
        self.point.file_name().map_or_else(
            || t!("Sistema de arquivos (/)", "File system (/)").into(),
            |s| s.to_string_lossy().into_owned(),
        )
    }
}

fn field(bytes: &[libc::c_char]) -> OsString {
    OsString::from_vec(
        bytes
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect(),
    )
}

fn visible(point: &Path, flags: u32) -> bool {
    point == Path::new("/")
        || (point.parent() == Some(Path::new("/Volumes"))
            && point.file_name().is_some()
            && flags & (libc::MNT_DONTBROWSE | libc::MNT_ROOTFS) as u32 == 0)
}

fn mount(entry: &libc::statfs) -> Option<Mount> {
    let point = PathBuf::from(field(&entry.f_mntonname));
    if !visible(&point, entry.f_flags) {
        return None;
    }
    Some(Mount {
        network: point != Path::new("/") && entry.f_flags & libc::MNT_LOCAL as u32 == 0,
        point,
        source: field(&entry.f_mntfromname).to_string_lossy().into_owned(),
        fs_type: field(&entry.f_fstypename).to_string_lossy().into_owned(),
        size: entry.f_blocks.saturating_mul(u64::from(entry.f_bsize)),
    })
}

/// Tabela inteira do kernel, com as montagens internas do APFS.
fn mount_table() -> Vec<libc::statfs> {
    // O controlador consulta discos e rede em paralelo. getfsstat usa memória
    // do chamador, ao contrário de getmntinfo. MNT_NOWAIT evita esperar pelo NAS.
    // SAFETY: com ponteiro nulo o sistema só informa quantos volumes há.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let mut entries = Vec::new();
    if count > 0 {
        // Margem para novos volumes montados entre as duas chamadas.
        let capacity = count as usize + 8;
        if let Ok(bytes) = i32::try_from(capacity * size_of::<libc::statfs>()) {
            // SAFETY: statfs do Darwin contém apenas inteiros e vetores de inteiros.
            entries = vec![unsafe { std::mem::zeroed::<libc::statfs>() }; capacity];
            // SAFETY: `entries` tem o tamanho informado em `bytes`.
            let n = unsafe { libc::getfsstat(entries.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
            entries.truncate(n.max(0) as usize);
        }
    }
    entries
}

/// st_dev não serve: /Users e outros firmlinks têm o dispositivo do volume Data.
pub fn mount_points() -> HashSet<PathBuf> {
    mount_table()
        .iter()
        .map(|entry| PathBuf::from(field(&entry.f_mntonname)))
        .collect()
}

pub(super) fn mounts() -> Vec<Mount> {
    let mut volumes: Vec<Mount> = mount_table().iter().filter_map(mount).collect();
    volumes.sort_by(|a, b| a.point.cmp(&b.point));
    if !volumes.first().is_some_and(|m| m.point == Path::new("/")) {
        volumes.insert(
            0,
            Mount {
                point: "/".into(),
                source: String::new(),
                fs_type: "root".into(),
                network: false,
                size: 0,
            },
        );
    }
    volumes
}

pub fn storage_state_signature() -> u64 {
    let mut hash = DefaultHasher::new();
    for m in mounts() {
        (m.point, m.source, m.fs_type, m.network).hash(&mut hash);
    }
    hash.finish()
}

pub fn list_storage_volumes() -> Vec<StorageVolume> {
    mounts()
        .into_iter()
        .filter(|m| !m.network)
        .map(|m| {
            let name = m.name();
            StorageVolume {
                display_name: name.clone(),
                short_label: name,
                tooltip: format!("{}\n{}", m.point.display(), m.fs_type),
                is_system_root: m.point == Path::new("/"),
                mount_point: Some(m.point),
                fs_type: m.fs_type,
                size_bytes: m.size,
                // A tabela não informa se o disco físico é removível. Sem device_path
                // a interface deixa a desmontagem e a ejeção de discos para o Finder.
                device_path: None,
                parent_disk: None,
                is_removable: false,
                is_encrypted: false,
            }
        })
        .collect()
}

pub fn complete_volume(_volume: &mut StorageVolume) {}

fn use_finder() -> String {
    t!(
        "Gerencie os discos pelo Finder ou pelo Utilitário de Disco.",
        "Manage disks in Finder or Disk Utility."
    )
    .into()
}

pub fn mount_block_device(_device_path: &Path) -> Result<PathBuf, String> {
    Err(use_finder())
}

pub fn unlock_and_mount_luks(_device_path: &Path, _passphrase: &str) -> Result<PathBuf, String> {
    Err(t!(
        "O desbloqueio LUKS está disponível no Linux.",
        "LUKS unlocking is available on Linux."
    )
    .into())
}

pub fn unmount_block_device(_device_path: &Path) -> Result<(), String> {
    Err(use_finder())
}

pub fn eject_block_device(_device_path: &Path, _parent_disk: Option<&Path>) -> Result<(), String> {
    Err(use_finder())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_root_and_visible_volumes_are_browsable() {
        let hidden = libc::MNT_DONTBROWSE as u32;
        assert!(visible(Path::new("/"), hidden));
        assert!(visible(Path::new("/Volumes/Meu Disco"), 0));
        assert!(!visible(Path::new("/Volumes/Backup"), hidden));
        for path in [
            "/System/Volumes/Data",
            "/Volumes",
            "/Volumes/A/B",
            "/Volumes/..",
            "/dev",
        ] {
            assert!(!visible(Path::new(path), 0), "{path}");
        }
    }
}
