use crate::core::models::format_size;
use crate::platform::types::StorageVolume;
use crate::platform::windows::fs_ops::to_wide_null;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_EJECT_MEDIA,
};
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
};

pub fn storage_state_signature() -> u64 {
    unsafe { GetLogicalDrives() as u64 }
}

pub fn list_storage_volumes() -> Vec<StorageVolume> {
    let mask = unsafe { GetLogicalDrives() };
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .to_ascii_uppercase();

    let mut volumes = Vec::new();
    for bit in 0..26u32 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let root_str = format!("{letter}:\\");
        let wide_root = to_wide_null(OsStr::new(&root_str));
        let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };

        // Mapped network drives are listed in the Network section.
        if drive_type == DRIVE_REMOTE {
            continue;
        }

        let mut vol_name = [0u16; 261];
        let mut fs_name = [0u16; 64];
        let got_info = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        };

        let label = if got_info != 0 {
            let len = vol_name.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&vol_name[..len])
                .trim()
                .to_string()
        } else {
            String::new()
        };
        let fs_type = if got_info != 0 {
            let len = fs_name.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&fs_name[..len]).trim().to_string()
        } else {
            String::new()
        };

        let mut total_bytes = 0u64;
        let mut free_bytes = 0u64;
        unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_bytes,
                &mut total_bytes,
                std::ptr::null_mut(),
            );
        }

        let is_removable = drive_type == DRIVE_REMOVABLE || drive_type == DRIVE_CDROM;
        let is_system_root = format!("{letter}:") == sys_drive;
        let short_label = if label.is_empty() {
            match drive_type {
                DRIVE_REMOVABLE => tf!(
                    "Unidade removível ({letter}:)",
                    "Removable drive ({letter}:)"
                ),
                DRIVE_CDROM => tf!("Unidade óptica ({letter}:)", "Optical drive ({letter}:)"),
                DRIVE_RAMDISK => format!("RAM Disk ({letter}:)"),
                DRIVE_FIXED => tf!("Disco local ({letter}:)", "Local disk ({letter}:)"),
                _ => tf!("Unidade ({letter}:)", "Drive ({letter}:)"),
            }
        } else {
            format!("{label} ({letter}:)")
        };

        let size_txt = if total_bytes > 0 {
            format_size(total_bytes)
        } else {
            String::new()
        };
        let display_name = if size_txt.is_empty() {
            short_label.clone()
        } else {
            format!("{short_label} · {size_txt}")
        };

        let tooltip = tf!(
            "{short_label}\nSistema de arquivos: {}\nCapacidade: {} · Livre: {}",
            "{short_label}\nFile system: {}\nCapacity: {} · Free: {}",
            if fs_type.is_empty() { "—" } else { &fs_type },
            if total_bytes > 0 {
                format_size(total_bytes)
            } else {
                "—".into()
            },
            if total_bytes > 0 {
                format_size(free_bytes)
            } else {
                "—".into()
            },
        );

        volumes.push(StorageVolume {
            display_name,
            short_label,
            device_path: Some(PathBuf::from(format!("\\\\.\\{letter}:"))),
            parent_disk: None,
            mount_point: Some(PathBuf::from(&root_str)),
            fs_type,
            size_bytes: total_bytes,
            is_removable,
            is_system_root,
            is_encrypted: false,
            tooltip,
        });
    }

    volumes.sort_by(|a, b| {
        b.is_system_root
            .cmp(&a.is_system_root)
            .then_with(|| a.mount_point.cmp(&b.mount_point))
    });
    volumes
}

/// Completa uma unidade antes de mostrar as propriedades: no Windows a listagem já traz tudo.
pub fn complete_volume(_volume: &mut StorageVolume) {}

/// O std já entrega pastas de montagem e junções como links, que a contagem não segue.
pub fn mount_points() -> HashSet<PathBuf> {
    HashSet::new()
}

pub fn mount_block_device(device_path: &Path) -> Result<PathBuf, String> {
    if device_path.is_dir() {
        Ok(device_path.to_path_buf())
    } else {
        Err(t!(
            "No Windows as unidades locais são montadas automaticamente pelo sistema.",
            "On Windows, local drives are mounted automatically by the system."
        )
        .to_string())
    }
}

pub fn unlock_and_mount_luks(_device_path: &Path, _passphrase: &str) -> Result<PathBuf, String> {
    Err(t!(
        "Volumes LUKS são suportados no Linux; no Windows use o desbloqueio BitLocker do sistema.",
        "LUKS volumes are supported on Linux; on Windows use the system's BitLocker unlock."
    )
    .to_string())
}

pub fn unmount_block_device(device_path: &Path) -> Result<(), String> {
    eject_block_device(device_path, None)
}

pub fn eject_block_device(device_path: &Path, _parent_disk: Option<&Path>) -> Result<(), String> {
    let dev_wide = to_wide_null(device_path.as_os_str());
    let handle = unsafe {
        CreateFileW(
            dev_wide.as_ptr(),
            0x8000_0000 | 0x4000_0000, // GENERIC_READ | GENERIC_WRITE
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(tf!(
            "Não foi possível abrir a unidade {} para ejeção segura.",
            "Could not open the drive {} for safe ejection.",
            device_path.display()
        ));
    }
    let mut bytes_returned = 0u32;
    let locked = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_LOCK_VOLUME,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    let dismounted = if locked != 0 {
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_DISMOUNT_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        }
    } else {
        0
    };
    let ejected = if dismounted != 0 {
        unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_EJECT_MEDIA,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        }
    } else {
        0
    };
    unsafe { CloseHandle(handle) };

    if locked == 0 {
        return Err(t!("A unidade está em uso por outro processo. Feche os arquivos abertos e tente novamente.", "The drive is in use by another process. Close the open files and try again.").to_string());
    }
    if dismounted == 0 && ejected == 0 {
        return Err(t!(
            "Não foi possível ejetar a unidade com segurança.",
            "Could not eject the drive safely."
        )
        .to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_drive_comes_first_with_size_and_file_system() {
        let volumes = list_storage_volumes();
        for v in &volumes {
            println!(
                "{:?}",
                (
                    &v.display_name,
                    &v.mount_point,
                    &v.fs_type,
                    v.size_bytes,
                    v.is_removable
                )
            );
        }
        for share in crate::platform::windows::network::list_mounted_network_shares() {
            println!(
                "rede: {:?}",
                (&share.display_name, &share.mount_point, &share.source)
            );
        }
        let first = volumes.first().expect("pelo menos o disco do sistema");
        assert!(first.is_system_root && first.size_bytes > 0 && !first.fs_type.is_empty());
    }
}
