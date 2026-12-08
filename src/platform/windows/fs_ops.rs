use crate::platform::windows::copier::rename_noreplace;
use crate::core::file_snapshot::FileSnapshot;
use crate::core::paths::normalize_lexical;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

pub(crate) fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Converts a path into a NUL-terminated UTF-16 buffer, prepending `\\?\` (or `\\?\UNC\`)
/// when the path length approaches MAX_PATH so long Windows paths work reliably.
pub(crate) fn to_wide_long_path(path: &Path) -> Vec<u16> {
    let raw = path.to_string_lossy();
    if raw.starts_with("\\\\?\\") || raw.len() < 240 {
        return to_wide_null(path.as_os_str());
    }
    let normalized = raw.replace('/', "\\");
    let extended = if let Some(unc) = normalized.strip_prefix("\\\\") {
        format!("\\\\?\\UNC\\{unc}")
    } else {
        format!("\\\\?\\{normalized}")
    };
    OsStr::new(&extended)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(crate) fn file_id_for_handle(file: &File) -> Option<(u64, u64)> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return None;
    }
    let dev = info.dwVolumeSerialNumber as u64;
    let ino = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
    Some((dev, ino))
}

/// Abre só para consultar (sem pedir leitura), aceita pasta e não segue link nem junção.
fn file_id_for_path(path: &Path) -> Option<(u64, u64)> {
    let f = fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    file_id_for_handle(&f)
}

/// Volume em que o item está: mover dentro do mesmo volume é só renomear.
pub fn volume_id(path: &Path, _meta: &fs::Metadata) -> Option<u64> {
    file_id_for_path(path).map(|(volume, _)| volume)
}

fn windows_filetime_to_unix(ft: u64) -> (i64, i64) {
    // Windows FILETIME epoch is 1601-01-01 in 100ns ticks; Unix epoch is 1970-01-01.
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    let ticks = ft.saturating_sub(EPOCH_DIFF_100NS);
    let secs = (ticks / 10_000_000) as i64;
    let nsecs = ((ticks % 10_000_000) * 100) as i64;
    (secs, nsecs)
}

pub fn file_snapshot_from_metadata(path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    let attrs = meta.file_attributes();
    let (dev, ino) = file_id_for_path(path).unwrap_or((0, 0));
    let (mtime_sec, mtime_nsec) = windows_filetime_to_unix(meta.last_write_time());
    let (atime_sec, atime_nsec) = windows_filetime_to_unix(meta.last_access_time());
    FileSnapshot {
        dev,
        ino,
        len: meta.file_size(),
        mtime_sec,
        mtime_nsec,
        atime_sec,
        atime_nsec,
        mode: attrs,
        read_only: (attrs & FILE_ATTRIBUTE_READONLY) != 0,
    }
}

pub fn file_snapshot_from_open_file(file: &File, meta: &fs::Metadata) -> FileSnapshot {
    let attrs = meta.file_attributes();
    let (dev, ino) = file_id_for_handle(file).unwrap_or((0, 0));
    let (mtime_sec, mtime_nsec) = windows_filetime_to_unix(meta.last_write_time());
    let (atime_sec, atime_nsec) = windows_filetime_to_unix(meta.last_access_time());
    FileSnapshot {
        dev,
        ino,
        len: meta.file_size(),
        mtime_sec,
        mtime_nsec,
        atime_sec,
        atime_nsec,
        mode: attrs,
        read_only: (attrs & FILE_ATTRIBUTE_READONLY) != 0,
    }
}

pub fn same_path(left: &Path, right: &Path) -> bool {
    let l = normalize_lexical(left);
    let r = normalize_lexical(right);
    if l.to_string_lossy()
        .eq_ignore_ascii_case(&r.to_string_lossy())
    {
        return true;
    }
    if let (Some((ld, li)), Some((rd, ri))) = (file_id_for_path(&l), file_id_for_path(&r)) {
        return ld == rd && li == ri && (ld != 0 || li != 0);
    }
    false
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    let _src_meta = fs::symlink_metadata(source)?;
    if fs::symlink_metadata(target).is_ok() {
        let same_case_only = source
            .to_string_lossy()
            .eq_ignore_ascii_case(&target.to_string_lossy())
            || same_path(source, target);
        if same_case_only {
            let parent = source.parent().unwrap_or_else(|| Path::new("C:\\"));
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

pub fn atomic_replace(tmp_path: &Path, target_path: &Path) -> io::Result<()> {
    let src = to_wide_long_path(tmp_path);
    let dst = to_wide_long_path(target_path);
    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn is_hidden_entry(name: &str, meta: Option<&fs::Metadata>) -> bool {
    if let Some(m) = meta
        && (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0
    {
        return true;
    }
    name.starts_with('.')
}

pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

pub fn file_mode(meta: &fs::Metadata) -> u32 {
    meta.file_attributes()
}

pub fn set_owner_rw_permissions(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

pub fn hint_sequential_read(_file: &File) {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub free: u64,
    pub available: u64,
}

impl DiskSpace {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

pub fn disk_space(_path: &std::path::Path) -> std::io::Result<DiskSpace> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}
