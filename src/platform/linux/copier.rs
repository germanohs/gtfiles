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
/// - New files written unnamed (`O_TMPFILE`) and named with `linkat` only when complete; the
///   classic path (other filesystems, replacing a file) uses a temporary name and `renameat2`
pub struct LinuxNativeCopier {
    buffer: Vec<u8>,
    pub parallel_ranges: bool,
    /// `false` once `O_TMPFILE` + `linkat` proved unavailable here (filesystem, kernel or no `/proc`).
    #[cfg(target_os = "linux")]
    tmpfile: bool,
    /// Destination folder of the previous file, still open: the next file of the same folder
    /// skips opening it again (one `openat2` per folder per worker instead of one per file).
    #[cfg(target_os = "linux")]
    dest_dir: Option<File>,
    #[cfg(target_os = "linux")]
    dest_dir_path: std::path::PathBuf,
}

impl LinuxNativeCopier {
    pub fn new() -> Self {
        Self {
            buffer: Vec::new(),
            parallel_ranges: false,
            // `linkat` of an unnamed file: the direct form works for unprivileged processes only on
            // recent kernels; older ones need the `/proc/self/fd` form, so without `/proc` stay off.
            #[cfg(target_os = "linux")]
            tmpfile: Path::new("/proc/self/fd").is_dir(),
            #[cfg(target_os = "linux")]
            dest_dir: None,
            #[cfg(target_os = "linux")]
            dest_dir_path: std::path::PathBuf::new(),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn tmpfile_enabled(&self) -> bool {
        self.tmpfile
    }

    /// The open destination folder kept by [`Self::keep_dest_dir`], if it is `parent`.
    #[cfg(target_os = "linux")]
    pub fn take_dest_dir(&mut self, parent: &Path) -> Option<File> {
        if self.dest_dir.is_some() && self.dest_dir_path.as_os_str() == parent.as_os_str() {
            self.dest_dir.take()
        } else {
            None
        }
    }

    #[cfg(target_os = "linux")]
    pub fn keep_dest_dir(&mut self, parent: &Path, dir: File) {
        if self.dest_dir_path.as_os_str() != parent.as_os_str() {
            self.dest_dir_path.clear();
            self.dest_dir_path.push(parent);
        }
        self.dest_dir = Some(dir);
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
        self.fill(src_file, src_meta, &mut dst_file, cancel, on_written)?;
        Ok(true)
    }

    /// Same copy, but into an unnamed file (`O_TMPFILE`) inside `dir`; `publish_tmpfile` names it
    /// afterwards (`_name` is for systems where the file has to be born with its name). Nothing shows up in the folder before that and nothing is left behind if the
    /// copy fails or the process dies. `Ok(None)`: no `O_TMPFILE` here, nothing was done.
    #[cfg(target_os = "linux")]
    pub fn copy_to_tmpfile<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dir: &File,
        _name: &std::ffi::OsStr,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<Option<File>>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        use std::os::fd::FromRawFd;
        if !self.tmpfile {
            return Ok(None);
        }
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                c".".as_ptr(),
                libc::O_TMPFILE | libc::O_WRONLY | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            let err = io::Error::last_os_error();
            // Filesystems and kernels without O_TMPFILE answer with one of these.
            if matches!(
                err.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL | libc::ENOSYS)
            ) {
                self.tmpfile = false;
                return Ok(None);
            }
            return Err(err);
        }
        let mut dst_file = unsafe { File::from_raw_fd(fd) };
        self.fill(src_file, src_meta, &mut dst_file, cancel, on_written)?;
        Ok(Some(dst_file))
    }

    /// Content, `user.*` xattrs, timestamps and permission bits of `src_file` into the new, empty `dst_file`.
    fn fill<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dst_file: &mut File,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let src_fd = src_file.as_raw_fd();
        let dst_fd = dst_file.as_raw_fd();

        let length = src_meta.len;
        if length > 0 {
            // Fast path 1: instant CoW reflink on Btrfs / XFS / bcachefs. Across devices or on other
            // filesystems the kernel refuses it (EXDEV / EOPNOTSUPP) and the stream copy takes over.
            #[cfg(target_os = "linux")]
            let copied_via_reflink = unsafe { libc::ioctl(dst_fd, FICLONE, src_fd) } == 0;
            #[cfg(not(target_os = "linux"))]
            let copied_via_reflink = false;

            if copied_via_reflink {
                on_written(length)?;
            } else {
                // Advise sequential reading on source.
                unsafe {
                    libc::posix_fadvise(src_fd, 0, 0, libc::POSIX_FADV_SEQUENTIAL);
                }
                // Check if the file is sparse (allocated blocks < logical length).
                let is_sparse = src_file
                    .metadata()
                    .map(|m| m.blocks() * 512 < length && length >= 64 * 1024)
                    .unwrap_or(false);

                if is_sparse {
                    self.copy_sparse(src_file, dst_file, length, cancel, on_written)?;
                } else {
                    self.copy_stream(src_file, dst_file, length, cancel, on_written)?;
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

        Ok(())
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
                        if self.parallel_ranges && expected_len - total >= 256 << 20 {
                            return copy_ranges(src_file, dst_file, total, expected_len, cancel, on_written);
                        }
                        use_cfr = false;
                        src_file.seek(SeekFrom::Start(total))?;
                        dst_file.seek(SeekFrom::Start(total))?;
                    } else {
                        return Err(err);
                    }
                }
            }

            // Buffered fallback (1 MiB reusable buffer, zero per-file heap allocation).
            self.buffer.resize(FALLBACK_BUF_SIZE, 0);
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
        // A file that grew meanwhile is caught by the caller, which checks the size on the pinned
        // descriptor again after the copy (`validate_open_source`).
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
                    self.buffer.resize(FALLBACK_BUF_SIZE, 0);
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
/// `O_NONBLOCK`: a FIFO swapped in after the scan opens at once (and is then refused by type)
/// instead of hanging the worker; it changes nothing for regular files.
/// `_expected` (the scan's snapshot) is not compared here: the caller checks type, size and date
/// on the descriptor, and inode numbers are not stable on every network mount.
pub fn open_source_guarded(path: &Path, _expected: &FileSnapshot) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|err| match err.raw_os_error() {
            Some(libc::ELOOP) => io::Error::new(io::ErrorKind::InvalidInput, t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed.")),
            // With O_NONBLOCK a lease held by another process answers EWOULDBLOCK instead of waiting.
            Some(libc::EWOULDBLOCK) => io::Error::new(
                io::ErrorKind::PermissionDenied,
                t!("O arquivo de origem está bloqueado por outro processo.", "The source file is locked by another process."),
            ),
            _ => err,
        })?;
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

/// Opens a destination folder with the kernel refusing a symlink in ANY component of the path
/// (`openat2` + `RESOLVE_NO_SYMLINKS`, Linux 5.6+): one call instead of one `lstat` per component,
/// and what is created through the handle cannot be redirected by a link swapped in later.
/// `Ok(None)`: kernel without `openat2`.
#[cfg(target_os = "linux")]
pub fn open_dir_no_symlinks(path: &Path) -> io::Result<Option<File>> {
    use std::os::fd::FromRawFd;
    let c_path = path_to_cstring(path)?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_NO_SYMLINKS;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            libc::AT_FDCWD,
            c_path.as_ptr(),
            &how as *const libc::open_how,
            std::mem::size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        let err = io::Error::last_os_error();
        // ENOSYS: kernel older than 5.6. EPERM: a seccomp profile (old containers) that refuses it.
        return if matches!(err.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) { Ok(None) } else { Err(err) };
    }
    Ok(Some(unsafe { File::from_raw_fd(fd as libc::c_int) }))
}

/// Opens folder `dir` for deleting inside it. When `dir` is a selected `root` or lies under one,
/// the root is opened as usual (its own ancestors may be links, as today) and the rest of the
/// way is resolved by the kernel with no link and no escape (`RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`):
/// a folder swapped for a link after the scan cannot send the deletion elsewhere.
/// `Ok(None)`: kernel without `openat2`. A folder swapped for a link gives the "link skipped" error.
#[cfg(target_os = "linux")]
pub fn open_dir_beneath(dir: &Path, roots: &[std::path::PathBuf]) -> io::Result<Option<File>> {
    open_dir_beneath_raw(dir, roots).map_err(|err| {
        if matches!(err.raw_os_error(), Some(libc::ELOOP | libc::EXDEV)) {
            io::Error::new(io::ErrorKind::InvalidInput, t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."))
        } else {
            err
        }
    })
}

#[cfg(target_os = "linux")]
fn open_dir_beneath_raw(dir: &Path, roots: &[std::path::PathBuf]) -> io::Result<Option<File>> {
    use std::os::fd::FromRawFd;
    let open_plain = |path: &Path, nofollow: libc::c_int| -> io::Result<File> {
        let c = path_to_cstring(path)?;
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC | nofollow) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    };
    let Some(root) = roots.iter().filter(|r| dir.starts_with(r)).max_by_key(|r| r.as_os_str().len()) else {
        // Parent of a file selected on its own: opened as today, by its path.
        return open_plain(dir, 0).map(Some);
    };
    let root_fd = open_plain(root, libc::O_NOFOLLOW)?;
    let rel = dir.strip_prefix(root).unwrap_or(Path::new(""));
    if rel.as_os_str().is_empty() {
        return Ok(Some(root_fd));
    }
    let c_rel = path_to_cstring(rel)?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            root_fd.as_raw_fd(),
            c_rel.as_ptr(),
            &how as *const libc::open_how,
            std::mem::size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        let err = io::Error::last_os_error();
        // ENOSYS: kernel older than 5.6. EPERM: a seccomp profile (old containers) that refuses it.
        return if matches!(err.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) { Ok(None) } else { Err(err) };
    }
    Ok(Some(unsafe { File::from_raw_fd(fd as libc::c_int) }))
}

/// `lstat` of `name` inside `dir`, without resolving the rest of the path again.
#[cfg(target_os = "linux")]
pub fn stat_at(dir: &File, name: &std::ffi::OsStr) -> io::Result<libc::stat> {
    let c_name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, t!("Caminho contém byte nulo.", "Path contains a null byte.")))?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatat(dir.as_raw_fd(), c_name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(st)
}

/// Removes the file `name` inside `dir` (never a folder, never through a link: `unlinkat` acts on the entry).
#[cfg(target_os = "linux")]
pub fn unlink_at(dir: &File, name: &std::ffi::OsStr) -> io::Result<()> {
    let c_name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, t!("Caminho contém byte nulo.", "Path contains a null byte.")))?;
    if unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Removes the file `name` inside `dir` if it still is the one of the scan (`expected`): same
/// inode, size and date (a file swapped for another with the same size and date is preserved
/// too). Never a link, and a read-only file is preserved.
#[cfg(target_os = "linux")]
pub fn remove_file_at_checked(dir: &File, name: &std::ffi::OsStr, expected: &FileSnapshot) -> io::Result<()> {
    let st = stat_at(dir, name)?;
    if st.st_mode & libc::S_IFMT == libc::S_IFLNK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."),
        ));
    }
    if st.st_dev != expected.dev
        || st.st_ino != expected.ino
        || st.st_size as u64 != expected.len
        || st.st_mtime != expected.mtime_sec
        || st.st_mtime_nsec != expected.mtime_nsec
    {
        return Err(io::Error::other(
            t!("Arquivo alterado depois da varredura. Atualize a lista e tente novamente.", "File changed after the scan. Refresh the list and try again."),
        ));
    }
    if st.st_mode & 0o200 == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!("O arquivo é somente leitura e foi preservado.", "The file is read-only and was preserved."),
        ));
    }
    unlink_at(dir, name)
}

/// Creates the folder `name` inside `dir` (mode 0777 minus umask, like `create_dir`).
#[cfg(target_os = "linux")]
pub fn make_dir_at(dir: &File, name: &std::ffi::OsStr) -> io::Result<()> {
    let c_name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, t!("Caminho contém byte nulo.", "Path contains a null byte.")))?;
    if unsafe { libc::mkdirat(dir.as_raw_fd(), c_name.as_ptr(), 0o777) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Gives the finished unnamed file its `name` inside `dir`. Atomic, and never replaces an
/// existing entry (`EEXIST`).
#[cfg(target_os = "linux")]
pub fn publish_tmpfile(file: &File, dir: &File, name: &std::ffi::OsStr) -> io::Result<()> {
    let c_name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, t!("Caminho contém byte nulo.", "Path contains a null byte.")))?;
    // Direct form first: recent kernels accept it for a file this process opened itself; older ones
    // want a capability and answer ENOENT, and then the `/proc` form below does the same job.
    let rc = unsafe {
        libc::linkat(file.as_raw_fd(), c"".as_ptr(), dir.as_raw_fd(), c_name.as_ptr(), libc::AT_EMPTY_PATH)
    };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(libc::ENOENT) {
        return Err(err);
    }
    let c_fd = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).unwrap();
    let rc = unsafe {
        libc::linkat(
            libc::AT_FDCWD,
            c_fd.as_ptr(),
            dir.as_raw_fd(),
            c_name.as_ptr(),
            libc::AT_SYMLINK_FOLLOW,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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
/// Only for a single large dense file after both native copy methods declined.
/// Explicit offsets keep the two lanes independent. Progress stays on the caller.
fn copy_ranges(
    src: &File,
    dst: &File,
    mut pos: u64,
    end: u64,
    cancel: &CancelToken,
    report: &mut impl FnMut(u64) -> io::Result<()>,
) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    let mut buffers = vec![0; 2 * CHUNK_SIZE];
    while pos < end {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let n = (end - pos).min(buffers.len() as u64) as usize;
        let (left, right) = buffers[..n].split_at_mut(n.min(CHUNK_SIZE));
        let transfer = |buf: &mut [u8], offset| {
            src.read_exact_at(buf, offset)?;
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            dst.write_all_at(buf, offset)
        };
        let (a, b) = rayon::join(|| transfer(left, pos), || transfer(right, pos + CHUNK_SIZE as u64));
        a?;
        b?;
        pos += n as u64;
        report(n as u64)?;
    }
    Ok(())
}

#[cfg(test)]
mod range_tests {
    use super::*;
    #[test]
    fn positional_ranges_are_exact_and_cancellable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input");
        let dst = dir.path().join("output");
        let data: Vec<_> = (0..2 * CHUNK_SIZE + 19).map(|i| (i % 251) as u8).collect();
        fs::write(&path, &data).unwrap();
        let f = File::open(&path).unwrap();
        let out = File::create(&dst).unwrap();
        let mut bytes = 0;
        copy_ranges(&f, &out, 0, data.len() as u64, &CancelToken::new(), &mut |n| {
            bytes += n;
            Ok(())
        })
        .unwrap();
        assert_eq!(bytes, data.len() as u64);
        assert_eq!(fs::read(dst).unwrap(), data);
        let token = CancelToken::new();
        token.cancel();
        assert!(copy_ranges(&f, &out, 0, 10, &token, &mut |_| panic!()).is_err());
    }
}
