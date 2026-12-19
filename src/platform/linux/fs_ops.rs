pub use crate::platform::files::safe_rename;
pub use crate::platform::unix_fs_ops::*;

use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::Path;

/// `true` em btrfs: lá cada criação/remoção é uma transação na árvore de metadados e a
/// localidade (arquivos da mesma pasta juntos, poucas threads na exclusão) é o que rende.
/// Em ext4/XFS/F2FS o gargalo é a trava por pasta → intercalar pastas e usar muitas threads.
pub fn is_btrfs(path: &Path) -> bool {
    fs_type(path) == Some(libc::BTRFS_SUPER_MAGIC as u32)
}

/// Só ajustamos a fila ao número de CPUs em sistemas de arquivos locais conhecidos.
pub(crate) fn is_local_fs(path: &Path) -> bool {
    fs_type(path).is_some_and(|kind| kind == libc::TMPFS_MAGIC as u32 || disk_fs(kind))
}

/// Confere o arquivo já aberto. Uma subpasta pode estar em outra montagem.
pub(super) fn is_local_disk(file: &File) -> bool {
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::fstatfs(file.as_raw_fd(), &mut st) } == 0) && disk_fs(st.f_type as u32)
}

fn disk_fs(kind: u32) -> bool {
    [
        libc::BTRFS_SUPER_MAGIC,
        libc::EXT4_SUPER_MAGIC,
        libc::F2FS_SUPER_MAGIC,
        libc::XFS_SUPER_MAGIC,
    ]
    .iter()
    .any(|&local| local as u32 == kind)
}

fn fs_type(path: &Path) -> Option<u32> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0).then_some(st.f_type as u32)
}

/// O mesmo teste de `is_hidden_entry` para um item de listagem, sem consultar o arquivo.
pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().first() == Some(&b'.')
}

pub fn is_hidden_entry(name: &str, _meta: Option<&fs::Metadata>) -> bool {
    name.starts_with('.')
}

pub fn hint_sequential_read(file: &File) {
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL);
    }
}
