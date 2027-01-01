//! Retrato de um arquivo no inventário, usado para notar mudanças antes de publicar ou excluir.
use std::fs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyConflictMode {
    Rename,
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSnapshot {
    pub dev: u64,
    pub ino: u64,
    pub len: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
    pub atime_sec: i64,
    pub atime_nsec: i64,
    pub mode: u32,
    pub read_only: bool,
}

/// Tipo de um item encontrado pela varredura de uma pasta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
    /// Link simbólico ou junção: nunca é percorrido.
    Link,
    /// FIFO, socket, dispositivo.
    Other,
}

/// Um item da listagem de uma pasta, como cada sistema o entrega (`platform::fs_ops::scan_dir`).
pub struct ScanEntry {
    pub name: std::ffi::OsString,
    /// Tipo e retrato do item; `Err` se não deu para consultá-lo.
    pub info: std::io::Result<(EntryKind, FileSnapshot)>,
}

impl FileSnapshot {
    pub fn from_metadata(meta: &fs::Metadata) -> Self {
        // Cada sistema guarda datas, permissões e atributos do seu jeito.
        crate::platform::fs_ops::file_snapshot_from_metadata(std::path::Path::new(""), meta)
    }

    pub fn matches_content(&self, other: &Self) -> bool {
        self.len == other.len
            && self.mtime_sec == other.mtime_sec
            && self.mtime_nsec == other.mtime_nsec
    }

    /// O próprio link simbólico, não o item para onde ele aponta.
    pub(crate) fn is_link(&self) -> bool {
        self.mode & libc::S_IFMT == libc::S_IFLNK
    }

    /// Um bloco de 4 KiB pode estar ausente. Arquivos menores costumam estar
    /// embutidos no inode no Btrfs e não precisam da leitura por extensões.
    pub(crate) fn may_be_sparse(&self, blocks: u64) -> bool {
        self.len >= 4096 && blocks.saturating_mul(512) < self.len
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
}
