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
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mode = meta.mode();
            Self {
                dev: meta.dev(),
                ino: meta.ino(),
                len: meta.len(),
                mtime_sec: meta.mtime(),
                mtime_nsec: meta.mtime_nsec(),
                atime_sec: meta.atime(),
                atime_nsec: meta.atime_nsec(),
                mode,
                read_only: (mode & 0o200) == 0,
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // Com sinal: uma data anterior a 1970 fica negativa em vez de virar 1970.
            const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
            let attrs = meta.file_attributes();
            let mt = (meta.last_write_time() as i64).saturating_sub(EPOCH_DIFF_100NS);
            let at = (meta.last_access_time() as i64).saturating_sub(EPOCH_DIFF_100NS);
            Self {
                dev: 0,
                ino: 0,
                len: meta.file_size(),
                mtime_sec: mt.div_euclid(10_000_000),
                mtime_nsec: mt.rem_euclid(10_000_000) * 100,
                atime_sec: at.div_euclid(10_000_000),
                atime_nsec: at.rem_euclid(10_000_000) * 100,
                mode: attrs,
                read_only: (attrs & 0x1) != 0,
            }
        }
    }

    pub fn matches_content(&self, other: &Self) -> bool {
        self.len == other.len
            && self.mtime_sec == other.mtime_sec
            && self.mtime_nsec == other.mtime_nsec
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
}
