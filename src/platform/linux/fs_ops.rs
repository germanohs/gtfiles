#[path = "../unix_fs_ops.rs"]
mod unix;
pub use unix::*;

use super::copier::rename_noreplace;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use uuid::Uuid;

/// `true` em btrfs: lá cada criação/remoção é uma transação na árvore de metadados e a
/// localidade (arquivos da mesma pasta juntos, poucas threads na exclusão) é o que rende.
/// Em ext4/XFS/F2FS o gargalo é a trava por pasta → intercalar pastas e usar muitas threads.
pub fn is_btrfs(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statfs(c.as_ptr(), &mut st) == 0 && st.f_type as i64 == 0x9123_683E }
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    let src_meta = fs::symlink_metadata(source)?;
    if let Ok(tgt_meta) = fs::symlink_metadata(target) {
        if src_meta.dev() == tgt_meta.dev() && src_meta.ino() == tgt_meta.ino() {
            let parent = source.parent().unwrap_or_else(|| Path::new("/"));
            let temp = parent.join(format!(".gt-rename-{}", Uuid::new_v4().simple()));
            fs::rename(source, &temp)?;
            if let Err(err) = fs::rename(&temp, target) {
                let _ = fs::rename(&temp, source);
                return Err(err);
            }
            return Ok(());
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("Já existe um item com esse nome.", "An item with that name already exists."),
        ));
    }
    rename_noreplace(source, target)
}

/// O mesmo teste de `is_hidden_entry` para um item de listagem, sem consultar o arquivo.
pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().first() == Some(&b'.')
}

pub fn is_hidden_entry(name: &str, _meta: Option<&fs::Metadata>) -> bool {
    name.starts_with('.')
}

pub fn hint_sequential_read(file: &File) {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = file;
}
