use crate::platform::windows::fs_ops::{is_link_or_reparse, to_wide_long_path};
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, SetFileTime, FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_READ,
};

const BUF_SIZE: usize = 1024 * 1024; // 1 MiB reusable worker buffer

pub type NativeCopier = WindowsNativeCopier;
pub type LinuxNativeCopier = WindowsNativeCopier;

pub struct WindowsNativeCopier {
    buffer: Vec<u8>,
}

impl WindowsNativeCopier {
    pub fn new() -> Self {
        Self {
            buffer: vec![0u8; BUF_SIZE],
        }
    }

    pub fn copy_to_new_file<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dst_path: &Path,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> Result<bool, io::Error>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        let mut dst_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst_path)?;

        if src_meta.len > 0 {
            let _ = dst_file.set_len(src_meta.len);
        }

        let mut total = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let n = match src_file.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            dst_file.write_all(&self.buffer[..n])?;
            total += n as u64;
            on_written(n as u64)?;
        }

        if total != src_meta.len {
            dst_file.set_len(total)?;
        }

        let _ = preserve_timestamps(&dst_file, src_meta);
        dst_file.flush()?;
        Ok(false)
    }
}

impl Default for WindowsNativeCopier {
    fn default() -> Self {
        Self::new()
    }
}

/// Opens a source file with `FILE_SHARE_READ` guard while rejecting symlinks & NTFS junctions.
pub fn open_source_guarded(path: &Path) -> io::Result<File> {
    let lmeta = fs::symlink_metadata(path)?;
    if is_link_or_reparse(&lmeta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."),
        ));
    }
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
        .open(path)
}

/// Publishes a file without overwriting an existing destination.
pub fn rename_noreplace(src: &Path, dst: &Path) -> io::Result<()> {
    let src_w = to_wide_long_path(src);
    let dst_w = to_wide_long_path(dst);
    // MoveFileExW without MOVEFILE_REPLACE_EXISTING atomically fails if `dst` already exists.
    let ok = unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(183) || err.raw_os_error() == Some(80) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                t!("Destino já existe", "Destination already exists"),
            ));
        }
        return Err(err);
    }
    Ok(())
}

fn unix_to_filetime(secs: i64, nsecs: i64) -> FILETIME {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    let ticks = (secs.max(0) as u64)
        .saturating_mul(10_000_000)
        .saturating_add((nsecs.max(0) as u64) / 100)
        .saturating_add(EPOCH_DIFF_100NS);
    FILETIME {
        dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    }
}

fn preserve_timestamps(file: &File, snap: &FileSnapshot) -> io::Result<()> {
    let atime = unix_to_filetime(snap.atime_sec, snap.atime_nsec);
    let mtime = unix_to_filetime(snap.mtime_sec, snap.mtime_nsec);
    let ok = unsafe {
        SetFileTime(
            file.as_raw_handle(),
            std::ptr::null(),
            &atime,
            &mtime,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, t!("Operação cancelada pelo usuário.", "Operation canceled by the user."))
}
