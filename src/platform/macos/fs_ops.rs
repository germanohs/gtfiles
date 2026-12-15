#[path = "../unix_fs_ops.rs"]
mod unix;
pub use unix::*;

use super::copier::rename_noreplace;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::macos::fs::MetadataExt;
use std::path::Path;
use uuid::Uuid;

pub fn is_btrfs(_path: &Path) -> bool {
    false
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    if !same_path(source, target) {
        return rename_noreplace(source, target);
    }

    // Em volumes que ignoram maiúsculas, os dois nomes podem apontar para a mesma entrada.
    // Nem a troca de nome nem a recuperação podem sobrescrever uma entrada criada no meio.
    let tmp = source.with_file_name(format!(".gt-rename-{}", Uuid::new_v4().simple()));
    rename_noreplace(source, &tmp)?;
    if let Err(err) = rename_noreplace(&tmp, target) {
        if let Err(restore) = rename_noreplace(&tmp, source) {
            return Err(io::Error::other(tf!(
                "{err}. Falha ao restaurar o nome ({restore}). Verifique o arquivo em {}.",
                "{err}. Could not restore the name ({restore}). Check the file at {}.",
                tmp.display()
            )));
        }
        return Err(err);
    }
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
    fn case_only_rename_keeps_other_entries() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("arquivo");
        let dst = dir.path().join("Arquivo");
        let other = dir.path().join("outro");
        fs::write(&src, "original").unwrap();
        fs::write(&other, "existente").unwrap();
        assert_eq!(
            safe_rename(&src, &other).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        safe_rename(&src, &dst).unwrap();
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 2);
        assert!(entries.contains(&dst));
        assert_eq!(fs::read_to_string(dst).unwrap(), "original");
        assert_eq!(fs::read_to_string(other).unwrap(), "existente");
    }

    #[test]
    fn finder_hidden_flag_applies_to_both_views() {
        let dir = tempfile::tempdir().unwrap();
        let file = File::create(dir.path().join("item")).unwrap();
        assert!(is_hidden_entry(".item", None));
        assert!(!is_hidden_entry("item", Some(&file.metadata().unwrap())));
        // SAFETY: altera apenas o arquivo temporário aberto por este teste.
        assert_eq!(
            unsafe { libc::fchflags(file.as_raw_fd(), libc::UF_HIDDEN) },
            0
        );
        assert!(is_hidden_entry("item", Some(&file.metadata().unwrap())));
        let entry = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        assert!(is_hidden_dir_entry(&entry));
    }
}
