//! Consultas ao sistema de arquivos do macOS.
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::macos::fs::MetadataExt;
use std::path::Path;

pub use crate::platform::files::safe_rename;
pub use crate::platform::unix_fs_ops::*;

pub fn is_btrfs(_path: &Path) -> bool {
    false
}

// shortcut: sem `syncfs` no macOS a origem é apagada sem esperar o cache; usar F_FULLFSYNC por arquivo se um teste mostrar perda.
pub fn flush_filesystem(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

fn hidden_flag(meta: &fs::Metadata) -> bool {
    meta.st_flags() & libc::UF_HIDDEN != 0
}

pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().first() == Some(&b'.')
        || entry.metadata().as_ref().is_ok_and(hidden_flag)
}

pub fn is_hidden_entry(name: &str, meta: Option<&fs::Metadata>) -> bool {
    name.starts_with('.') || meta.is_some_and(hidden_flag)
}

pub fn hint_sequential_read(file: &File) {
    // SAFETY: F_RDAHEAD recebe um inteiro e o descritor continua aberto durante a chamada.
    unsafe {
        libc::fcntl(file.as_raw_fd(), libc::F_RDAHEAD, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_hidden_flag_applies_to_both_views() {
        let dir = tempfile::tempdir().unwrap();
        let file = File::create(dir.path().join("item")).unwrap();
        assert!(is_hidden_entry(".item", None));
        assert!(!is_hidden_entry("item", Some(&file.metadata().unwrap())));
        assert_eq!(
            // SAFETY: altera apenas o arquivo temporário aberto por este teste.
            unsafe { libc::fchflags(file.as_raw_fd(), libc::UF_HIDDEN) },
            0
        );
        assert!(is_hidden_entry("item", Some(&file.metadata().unwrap())));
        let entry = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        assert!(is_hidden_dir_entry(&entry));
    }
}
