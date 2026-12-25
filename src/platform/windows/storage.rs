//! Unidades do Windows: listagem pelas letras e ejeção segura.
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

use crate::core::models::format_size;
use crate::platform::types::StorageVolume;
use crate::platform::windows::fs_ops::to_wide_null;

pub fn storage_state_signature() -> u64 {
    // SAFETY: a chamada não recebe nada.
    unsafe { GetLogicalDrives() as u64 }
}

pub fn list_storage_volumes() -> Vec<StorageVolume> {
    // SAFETY: a chamada não recebe nada.
    let mask = unsafe { GetLogicalDrives() };
    let system_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .to_ascii_uppercase();
    let mut volumes: Vec<_> = ('A'..='Z')
        .enumerate()
        .filter(|&(bit, _)| mask & (1 << bit) != 0)
        .filter_map(|(_, letter)| drive_volume(letter, &system_drive))
        .collect();
    volumes.sort_by(|a, b| {
        b.is_system_root
            .cmp(&a.is_system_root)
            .then_with(|| a.mount_point.cmp(&b.mount_point))
    });
    volumes
}

/// `None`: unidade de rede mapeada, que aparece na seção Rede.
fn drive_volume(letter: char, system_drive: &str) -> Option<StorageVolume> {
    let root = format!("{letter}:\\");
    let wide_root = to_wide_null(OsStr::new(&root));
    // SAFETY: `wide_root` termina em NUL.
    let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
    if drive_type == DRIVE_REMOTE {
        return None;
    }
    let (label, fs_type) = volume_names(&wide_root);
    let mut total_bytes = 0u64;
    let mut free_bytes = 0u64;
    // SAFETY: `wide_root` termina em NUL e os contadores são variáveis locais.
    unsafe {
        GetDiskFreeSpaceExW(
            wide_root.as_ptr(),
            &mut free_bytes,
            &mut total_bytes,
            std::ptr::null_mut(),
        );
    }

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
    // Um leitor vazio não informa a capacidade.
    let size = |bytes| (total_bytes > 0).then(|| format_size(bytes));
    let display_name = match size(total_bytes) {
        Some(size) => format!("{short_label} · {size}"),
        None => short_label.clone(),
    };
    let tooltip = tf!(
        "{short_label}\nSistema de arquivos: {}\nCapacidade: {} · Livre: {}",
        "{short_label}\nFile system: {}\nCapacity: {} · Free: {}",
        if fs_type.is_empty() { "—" } else { &fs_type },
        size(total_bytes).as_deref().unwrap_or("—"),
        size(free_bytes).as_deref().unwrap_or("—"),
    );
    Some(StorageVolume {
        display_name,
        short_label,
        device_path: Some(PathBuf::from(format!("\\\\.\\{letter}:"))),
        parent_disk: None,
        mount_point: Some(PathBuf::from(&root)),
        fs_type,
        size_bytes: total_bytes,
        is_removable: matches!(drive_type, DRIVE_REMOVABLE | DRIVE_CDROM),
        is_system_root: format!("{letter}:") == system_drive,
        is_encrypted: false,
        tooltip,
    })
}

/// Rótulo e sistema de arquivos; vazios quando não há mídia ou acesso.
fn volume_names(wide_root: &[u16]) -> (String, String) {
    let mut label = [0u16; 261];
    let mut fs_name = [0u16; 64];
    // SAFETY: `wide_root` termina em NUL e os tamanhos informados são os dos buffers.
    let ok = unsafe {
        GetVolumeInformationW(
            wide_root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    if ok == 0 {
        return (String::new(), String::new());
    }
    let text = |buffer: &[u16]| {
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&buffer[..len]).trim().to_string()
    };
    (text(&label), text(&fs_name))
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
    // SAFETY: `dev_wide` termina em NUL.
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
    let control = |code| {
        let mut returned = 0u32;
        // SAFETY: `handle` está aberto, e estes códigos não usam buffer.
        let ok = unsafe {
            DeviceIoControl(
                handle,
                code,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        ok != 0
    };
    // Cada passo depende do anterior; nem toda unidade tem mídia para ejetar.
    let locked = control(FSCTL_LOCK_VOLUME);
    let dismounted = locked && control(FSCTL_DISMOUNT_VOLUME);
    if dismounted {
        control(IOCTL_STORAGE_EJECT_MEDIA);
    }
    // SAFETY: `handle` foi aberto aqui e é fechado uma vez só.
    unsafe { CloseHandle(handle) };

    if !locked {
        return Err(t!("A unidade está em uso por outro processo. Feche os arquivos abertos e tente novamente.", "The drive is in use by another process. Close the open files and try again.").to_string());
    }
    if !dismounted {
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
