use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB chunks for copy_file_range
const FALLBACK_BUF_SIZE: usize = 1024 * 1024; // 1 MiB reusable worker buffer
const LARGE_FILE_THRESHOLD: u64 = 1024 * 1024 * 1024; // 1 GiB page-cache eviction hint

// Linux FICLONE ioctl number (`_IOW(0x94, 9, int)` = 0x40049409)
#[cfg(target_os = "linux")]
const FICLONE: libc::c_ulong = 0x4004_9409;

pub type NativeCopier = LinuxNativeCopier;

/// Reusable Linux high-performance native file copier (one instance per worker thread).
/// Combines:
/// - `O_NOFOLLOW` + `flock(LOCK_SH)` source integrity guard
/// - `FICLONE` CoW reflink (instant zero-copy on Btrfs / XFS / bcachefs when on same volume)
/// - `copy_file_range(2)` in 4 MiB chunks (kernel-space copy, zero userspace bounce)
/// - Sparse hole preservation (`SEEK_DATA` / `SEEK_HOLE`)
/// - `posix_fadvise(POSIX_FADV_DONTNEED)` for >= 1 GiB files (Linux equivalent of unbuffered I/O)
/// - Nanosecond timestamp (`futimens`), permission (`fchmod`), and `user.*` xattr preservation
/// - Atomic non-overwriting publish via `renameat2(..., RENAME_NOREPLACE)`
pub struct LinuxNativeCopier {
    buffer: Vec<u8>,
}

impl LinuxNativeCopier {
    pub fn new() -> Self {
        Self {
            buffer: vec![0u8; FALLBACK_BUF_SIZE],
        }
    }

    /// Copies `src_file` (already opened with `O_RDONLY | O_NOFOLLOW` and locked with `flock`)
    /// into a brand-new `dst_path` created exclusively (`O_CREAT | O_EXCL | O_NOFOLLOW`).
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

        // Create temporary destination atomically with owner rw (0600) so timestamps & xattrs succeed
        // even when the source file itself is read-only (0444).
        let mut dst_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .mode(0o600)
            .open(dst_path)?;

        let src_fd = src_file.as_raw_fd();
        let dst_fd = dst_file.as_raw_fd();

        // Advise sequential reading on source.
        unsafe {
            libc::posix_fadvise(src_fd, 0, 0, libc::POSIX_FADV_SEQUENTIAL);
        }

        let length = src_meta.len;
        if length > 0 {
            let mut copied_via_reflink = false;

            // Fast path 1: instant CoW reflink on Btrfs / XFS / bcachefs when on the same device.
            #[cfg(target_os = "linux")]
            if let Ok(dst_meta) = dst_file.metadata()
                && dst_meta.dev() == src_meta.dev
            {
                let rc = unsafe { libc::ioctl(dst_fd, FICLONE, src_fd) };
                if rc == 0 {
                    copied_via_reflink = true;
                    on_written(length)?;
                }
            }

            if !copied_via_reflink {
                // Check if the file is sparse (allocated blocks < logical length).
                let is_sparse = src_file
                    .metadata()
                    .map(|m| m.blocks() * 512 < length && length >= 64 * 1024)
                    .unwrap_or(false);

                if is_sparse {
                    self.copy_sparse(src_file, &mut dst_file, length, cancel, on_written)?;
                } else {
                    self.copy_stream(src_file, &mut dst_file, length, cancel, on_written)?;
                }
            }
        }

        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        // For >= 1 GiB files, hint the kernel to release page cache pages after write so
        // bulk copies do not evict the user's working set (Linux analog of NO_BUFFERING).
        if length >= LARGE_FILE_THRESHOLD {
            unsafe {
                libc::posix_fadvise(src_fd, 0, 0, libc::POSIX_FADV_DONTNEED);
                libc::posix_fadvise(dst_fd, 0, 0, libc::POSIX_FADV_DONTNEED);
            }
        }

        // Copy user.* extended attributes (Linux equivalent of NTFS Alternate Data Streams).
        copy_user_xattrs(src_fd, dst_fd);

        // Preserve nanosecond access/modification timestamps BEFORE restricting permissions.
        set_fd_times(
            dst_fd,
            src_meta.atime_sec,
            src_meta.atime_nsec,
            src_meta.mtime_sec,
            src_meta.mtime_nsec,
        )?;

        // Preserve exact POSIX permission bits (including read-only and executable bits),
        // stripping setuid/setgid for safety on copies.
        let mode = src_meta.mode & 0o0777;
        let rc = unsafe { libc::fchmod(dst_fd, mode) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(true)
    }

    fn copy_stream<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        expected_len: u64,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> Result<(), io::Error>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let src_fd = src_file.as_raw_fd();
        let dst_fd = dst_file.as_raw_fd();
        let mut total: u64 = 0;
        let mut use_cfr = cfg!(target_os = "linux");

        while total < expected_len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let remaining = (expected_len - total) as usize;

            if use_cfr {
                let to_copy = remaining.min(CHUNK_SIZE);
                let mut in_off = total as libc::loff_t;
                let mut out_off = total as libc::loff_t;
                let n = unsafe {
                    libc::copy_file_range(src_fd, &mut in_off, dst_fd, &mut out_off, to_copy, 0)
                };
                if n > 0 {
                    let count = n as u64;
                    total += count;
                    on_written(count)?;
                    continue;
                } else if n == 0 {
                    break;
                } else {
                    let err = io::Error::last_os_error();
                    let raw = err.raw_os_error().unwrap_or(0);
                    if raw == libc::EINTR {
                        continue;
                    }
                    if matches!(
                        raw,
                        libc::EXDEV | libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP
                    ) {
                        use_cfr = false;
                        src_file.seek(SeekFrom::Start(total))?;
                        dst_file.seek(SeekFrom::Start(total))?;
                    } else {
                        return Err(err);
                    }
                }
            }

            // Buffered fallback (1 MiB reusable buffer, zero per-file heap allocation).
            let to_read = remaining.min(self.buffer.len());
            let read = loop {
                match src_file.read(&mut self.buffer[..to_read]) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            };
            if read == 0 {
                break;
            }
            dst_file.write_all(&self.buffer[..read])?;
            total += read as u64;
            on_written(read as u64)?;
        }

        if total != expected_len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                t!("O arquivo foi truncado durante a cópia.", "The file was truncated during the copy."),
            ));
        }

        // Verify file did not grow past expected_len.
        let mut probe = [0u8; 1];
        src_file.seek(SeekFrom::Start(expected_len))?;
        if src_file.read(&mut probe)? > 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                t!("O arquivo cresceu durante a cópia.", "The file grew during the copy."),
            ));
        }
        Ok(())
    }

    fn copy_sparse<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        expected_len: u64,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> Result<(), io::Error>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let src_fd = src_file.as_raw_fd();
        let dst_fd = dst_file.as_raw_fd();
        dst_file.set_len(expected_len)?;

        let mut offset: u64 = 0;
        while offset < expected_len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let data_start = unsafe { libc::lseek(src_fd, offset as libc::off_t, libc::SEEK_DATA) };
            if data_start < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ENXIO) {
                    // Remainder of file is a sparse hole.
                    on_written(expected_len - offset)?;
                    return Ok(());
                }
                // SEEK_DATA not supported on this filesystem -> fallback to full stream copy.
                dst_file.set_len(0)?;
                src_file.seek(SeekFrom::Start(0))?;
                dst_file.seek(SeekFrom::Start(0))?;
                return self.copy_stream(src_file, dst_file, expected_len, cancel, on_written);
            }
            let data_start = (data_start as u64).min(expected_len);
            if data_start > offset {
                on_written(data_start - offset)?;
                offset = data_start;
            }
            if offset >= expected_len {
                break;
            }
            let hole_start = unsafe { libc::lseek(src_fd, offset as libc::off_t, libc::SEEK_HOLE) };
            let data_end = if hole_start < 0 {
                expected_len
            } else {
                (hole_start as u64).min(expected_len)
            };

            let mut pos = offset;
            while pos < data_end {
                if cancel.is_cancelled() {
                    return Err(cancelled_error());
                }
                let chunk = ((data_end - pos) as usize).min(CHUNK_SIZE);
                let mut in_off = pos as libc::loff_t;
                let mut out_off = pos as libc::loff_t;
                let n = unsafe {
                    libc::copy_file_range(src_fd, &mut in_off, dst_fd, &mut out_off, chunk, 0)
                };
                if n > 0 {
                    let count = n as u64;
                    pos += count;
                    on_written(count)?;
                } else {
                    src_file.seek(SeekFrom::Start(pos))?;
                    dst_file.seek(SeekFrom::Start(pos))?;
                    let to_read = ((data_end - pos) as usize).min(self.buffer.len());
                    let read = src_file.read(&mut self.buffer[..to_read])?;
                    if read == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            t!("O arquivo foi truncado durante a cópia.", "The file was truncated during the copy."),
                        ));
                    }
                    dst_file.write_all(&self.buffer[..read])?;
                    pos += read as u64;
                    on_written(read as u64)?;
                }
            }
            offset = data_end;
        }
        Ok(())
    }
}

impl Default for LinuxNativeCopier {
    fn default() -> Self {
        Self::new()
    }
}

/// Opens a source regular file without following symlinks and acquires a shared `flock`.
pub fn open_source_guarded(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    // Advisory shared lock prevents cooperative writers while allowing concurrent readers.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                t!("O arquivo de origem está bloqueado por outro processo.", "The source file is locked by another process."),
            ));
        }
        // Ignore ENOSYS / EOPNOTSUPP on filesystems without flock support.
    }
    Ok(file)
}

/// Atomically renames `src` to `dst` WITHOUT overwriting an existing file at `dst`.
/// Uses Linux `renameat2(AT_FDCWD, src, AT_FDCWD, dst, RENAME_NOREPLACE)` with safe fallback
/// to `link()` + `unlink()` on filesystems lacking `renameat2`.
pub fn rename_noreplace(src: &Path, dst: &Path) -> io::Result<()> {
    let c_src = path_to_cstring(src)?;
    let c_dst = path_to_cstring(dst)?;
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            c_src.as_ptr(),
            libc::AT_FDCWD,
            c_dst.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    let raw = err.raw_os_error().unwrap_or(0);
    if matches!(raw, libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) {
        // Safe non-overwriting fallback via hard-link + unlink.
        fs::hard_link(src, dst)?;
        let _ = fs::remove_file(src);
        return Ok(());
    }
    Err(err)
}

pub fn set_fd_times(
    fd: libc::c_int,
    atime_sec: i64,
    atime_nsec: i64,
    mtime_sec: i64,
    mtime_nsec: i64,
) -> io::Result<()> {
    let times = [
        libc::timespec {
            tv_sec: atime_sec as libc::time_t,
            tv_nsec: atime_nsec as libc::c_long,
        },
        libc::timespec {
            tv_sec: mtime_sec as libc::time_t,
            tv_nsec: mtime_nsec as libc::c_long,
        },
    ];
    let rc = unsafe { libc::futimens(fd, times.as_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Copies `user.*` extended attributes from source fd to destination fd (best-effort on filesystems without xattr).
fn copy_user_xattrs(src_fd: libc::c_int, dst_fd: libc::c_int) {
    let size = unsafe { libc::flistxattr(src_fd, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return;
    }
    let mut names = vec![0u8; size as usize];
    let actual = unsafe {
        libc::flistxattr(
            src_fd,
            names.as_mut_ptr() as *mut libc::c_char,
            names.len(),
        )
    };
    if actual <= 0 {
        return;
    }
    names.truncate(actual as usize);
    for attr_name in names.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        if !attr_name.starts_with(b"user.") {
            continue;
        }
        let Ok(c_name) = CString::new(attr_name) else {
            continue;
        };
        let val_len = unsafe { libc::fgetxattr(src_fd, c_name.as_ptr(), std::ptr::null_mut(), 0) };
        if val_len < 0 {
            continue;
        }
        let mut val = vec![0u8; val_len as usize];
        let got = unsafe {
            libc::fgetxattr(
                src_fd,
                c_name.as_ptr(),
                val.as_mut_ptr() as *mut libc::c_void,
                val.len(),
            )
        };
        if got >= 0 {
            unsafe {
                libc::fsetxattr(
                    dst_fd,
                    c_name.as_ptr(),
                    val.as_ptr() as *const libc::c_void,
                    got as usize,
                    0,
                );
            }
        }
    }
}

pub fn path_to_cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, t!("Caminho contém byte nulo.", "Path contains a null byte.")))
}

pub fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, t!("Operação cancelada.", "Operation canceled."))
}
