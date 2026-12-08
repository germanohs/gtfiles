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
    GetDiskFreeSpaceExW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

pub(crate) fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Converts a path into a NUL-terminated UTF-16 buffer, prepending `\\?\` (or `\\?\UNC\`)
/// when the path length approaches MAX_PATH so long Windows paths work reliably.
pub(crate) fn to_wide_long_path(path: &Path) -> Vec<u16> {
    const SEP: u16 = b'\\' as u16;
    const VERBATIM: [u16; 4] = [SEP, SEP, b'?' as u16, SEP];
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.starts_with(&VERBATIM) || wide.len() < 240 {
        return to_wide_null(path.as_os_str());
    }
    let mut out: Vec<u16> = VERBATIM.to_vec();
    let rest = if wide.starts_with(&[SEP, SEP]) {
        out.extend("UNC\\".encode_utf16());
        &wide[2..]
    } else {
        &wide[..]
    };
    out.extend(rest.iter().map(|&unit| if unit == b'/' as u16 { SEP } else { unit }));
    out.push(0);
    out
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

pub(crate) fn windows_filetime_to_unix(ft: u64) -> (i64, i64) {
    // Windows FILETIME epoch is 1601-01-01 in 100ns ticks; Unix epoch is 1970-01-01.
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    let ticks = ft.saturating_sub(EPOCH_DIFF_100NS);
    let secs = (ticks / 10_000_000) as i64;
    let nsecs = ((ticks % 10_000_000) * 100) as i64;
    (secs, nsecs)
}

/// Sem identificador de arquivo (`dev` = `ino` = 0): no Windows ele só existe com o arquivo
/// aberto, e abrir cada arquivo da varredura custaria mais que a própria cópia. Quem precisa do
/// identificador usa `file_snapshot_from_open_file` ou `same_path`.
pub fn file_snapshot_from_metadata(_path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    let attrs = meta.file_attributes();
    let (dev, ino) = (0, 0);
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
    // O destino primeiro: numa cópia ele quase nunca existe, e aí a origem nem é aberta.
    if let Some((rd, ri)) = file_id_for_path(&r)
        && let Some((ld, li)) = file_id_for_path(&l)
    {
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

/// Troca o destino pelo temporário em uma operação só, como o `rename` do Linux.
pub fn atomic_replace(tmp_path: &Path, target_path: &Path) -> io::Result<()> {
    fs::rename(tmp_path, target_path)
}

pub fn is_hidden_entry(name: &str, meta: Option<&fs::Metadata>) -> bool {
    if let Some(m) = meta
        && (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0
    {
        return true;
    }
    name.starts_with('.')
}

/// Link simbólico ou junção (pontos de nova análise que levam a outro lugar). Os outros pontos de
/// nova análise, como os arquivos na nuvem do OneDrive, são arquivos e pastas comuns para o app.
pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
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

/// A ordem e o número de threads do motor mudam em btrfs, que só existe no Linux.
pub fn is_btrfs(_path: &Path) -> bool {
    false
}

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

pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    let wide = to_wide_long_path(path);
    let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(DiskSpace { total, free, available })
}
