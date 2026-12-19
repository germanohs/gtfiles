use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub use crate::platform::unix_copier::*;

mod pipeline;

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB chunks for copy_file_range
const FALLBACK_BUF_SIZE: usize = 1024 * 1024; // 1 MiB reusable worker buffer
const CONTINUOUS_MIN: u64 = 32 << 20;
const WRITEBACK_STEP: u64 = 8 << 20;
const LARGE_FILE_THRESHOLD: u64 = 1024 * 1024 * 1024; // 1 GiB page-cache eviction hint

// Linux FICLONE ioctl number (`_IOW(0x94, 9, int)` = 0x40049409)
const FICLONE: libc::c_ulong = 0x4004_9409;

pub type NativeCopier = LinuxNativeCopier;

/// Reusable Linux high-performance native file copier (one instance per worker thread).
/// Combines:
/// - `O_NOFOLLOW` + `flock(LOCK_SH)` source integrity guard
/// - `FICLONE` CoW reflink (instant zero-copy on Btrfs / XFS / bcachefs when on same volume)
/// - `copy_file_range(2)` in 4 MiB chunks (kernel-space copy, zero userspace bounce)
/// - Sparse hole preservation (`SEEK_DATA` / `SEEK_HOLE`)
/// - Optional early writeback and data sync for large local transfers
/// - `posix_fadvise(POSIX_FADV_DONTNEED)` cache hint for >= 1 GiB files
/// - Nanosecond timestamp (`futimens`), permission (`fchmod`), and `user.*` xattr preservation
/// - New files written unnamed (`O_TMPFILE`) and named with `linkat` only when complete; the
///   classic path (other filesystems, replacing a file) uses a temporary name and `renameat2`
pub struct LinuxNativeCopier {
    buffer: Vec<u8>,
    /// Há uma vaga para adiantar a leitura de um arquivo isolado.
    pub parallel_ranges: bool,
    /// Antecipa a gravação em disco e espera os dados antes de publicar o arquivo.
    pub continuous_write: bool,
    /// `false` once `O_TMPFILE` + `linkat` proved unavailable here (filesystem, kernel or no `/proc`).
    tmpfile: bool,
    pub(in crate::platform) dest_dir: crate::platform::files::DestinationDir,
}

impl LinuxNativeCopier {
    pub fn new() -> Self {
        Self {
            buffer: Vec::new(),
            parallel_ranges: false,
            continuous_write: false,
            // `linkat` of an unnamed file: the direct form works for unprivileged processes only on
            // recent kernels; older ones need the `/proc/self/fd` form, so without `/proc` stay off.
            tmpfile: Path::new("/proc/self/fd").is_dir(),
            dest_dir: Default::default(),
        }
    }

    pub fn tmpfile_enabled(&self) -> bool {
        self.tmpfile
    }

    /// Copy into an unnamed file (`O_TMPFILE`) inside `dir`; `publish_tmpfile` names it
    /// afterwards (`_name` is for systems where the file has to be born with its name). Nothing shows up in the folder before that and nothing is left behind if the
    /// copy fails or the process dies. `Ok(None)`: no `O_TMPFILE` here, nothing was done.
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
    pub(in crate::platform) fn fill<F>(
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
            let copied_via_reflink = unsafe { libc::ioctl(dst_fd, FICLONE, src_fd) } == 0;

            if copied_via_reflink {
                on_written(length)?;
            } else {
                super::fs_ops::hint_sequential_read(src_file);
                let continuous = self.continuous_write
                    && length >= CONTINUOUS_MIN
                    && super::fs_ops::is_local_disk(src_file)
                    && super::fs_ops::is_local_disk(dst_file);
                // Check if the file is sparse (allocated blocks < logical length).
                let is_sparse = length >= 64 * 1024
                    && src_file.metadata().is_ok_and(|m| m.blocks() * 512 < length);

                if is_sparse {
                    self.copy_sparse(src_file, dst_file, length, continuous, cancel, on_written)?;
                } else {
                    self.copy_extent(
                        src_file,
                        dst_file,
                        0..length,
                        continuous,
                        cancel,
                        on_written,
                    )?;
                }
                // Uma única espera por arquivo, ainda antes de publicar o temporário.
                // Se falhar, a operação de mover também conserva a origem.
                if continuous && !cancel.is_cancelled() {
                    dst_file.sync_data()?;
                }
            }
        }

        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        // For >= 1 GiB files, ask the kernel to release clean cache pages.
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

    /// Intervalo contínuo de dados, tanto para um arquivo comum quanto entre lacunas.
    fn copy_extent(
        &mut self,
        src: &mut File,
        dst: &mut File,
        range: std::ops::Range<u64>,
        continuous: bool,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut pos = range.start;
        // Só os bytes transferidos nesta extensão entram no intervalo de gravação.
        // O progresso lógico dos buracos é tratado separadamente por copy_sparse.
        let dst_fd = dst.as_raw_fd();
        let mut submitted = range.start;
        let mut written = range.start;
        let mut early_write = continuous;
        let mut report = |delta| {
            on_written(delta)?;
            written += delta;
            if early_write && written - submitted >= WRITEBACK_STEP && written < range.end {
                if cancel.is_cancelled() {
                    return Err(cancelled_error());
                }
                early_write = start_writeback(dst_fd, submitted, written - submitted)?;
                submitted = written;
            }
            Ok(())
        };
        while pos < range.end {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let remaining = range.end - pos;
            let len = remaining.min(CHUNK_SIZE as u64) as usize;
            let mut from = pos as libc::loff_t;
            let mut to = from;
            // Os deslocamentos explícitos independem de SEEK_DATA e SEEK_HOLE.
            let n = unsafe {
                libc::copy_file_range(src.as_raw_fd(), &mut from, dst.as_raw_fd(), &mut to, len, 0)
            };
            if n > 0 {
                pos += n as u64;
                report(n as u64)?;
                continue;
            }
            if n == 0 {
                return Err(crate::platform::files::truncated_error());
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EXDEV | libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP) => {}
                _ => return Err(err),
            }
            if self.parallel_ranges
                && (remaining >= 256 << 20 || (continuous && remaining >= CONTINUOUS_MIN))
                && pipeline::copy(src, dst, pos, range.end, cancel, &mut report)?
            {
                return Ok(());
            }
            src.seek(SeekFrom::Start(pos))?;
            dst.seek(SeekFrom::Start(pos))?;
            self.buffer.resize(FALLBACK_BUF_SIZE, 0);
            return crate::platform::files::copy_buffered(
                src,
                dst,
                remaining,
                &mut self.buffer,
                cancel,
                &mut report,
            );
        }
        Ok(())
    }

    fn copy_sparse<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        expected_len: u64,
        continuous: bool,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> Result<(), io::Error>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let src_fd = src_file.as_raw_fd();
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
                // Sem SEEK_DATA, copie só o restante, sem contar novamente os bytes anteriores.
                return self.copy_extent(
                    src_file,
                    dst_file,
                    offset..expected_len,
                    continuous,
                    cancel,
                    on_written,
                );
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
            let data_end = if hole_start <= offset as libc::off_t {
                expected_len
            } else {
                (hole_start as u64).min(expected_len)
            };
            self.copy_extent(
                src_file,
                dst_file,
                offset..data_end,
                continuous,
                cancel,
                on_written,
            )?;
            offset = data_end;
        }
        Ok(())
    }
}

/// Pede ao kernel que comece a gravar. Não substitui sync_data no fim do arquivo.
fn start_writeback(fd: libc::c_int, offset: u64, len: u64) -> io::Result<bool> {
    // O descritor permanece aberto durante toda a cópia. O intervalo já foi escrito.
    let rc =
        unsafe { libc::sync_file_range(fd, offset as _, len as _, libc::SYNC_FILE_RANGE_WRITE) };
    if rc == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        // O kernel, a montagem ou o sandbox pode não aceitar a antecipação.
        Some(libc::ENOSYS | libc::EOPNOTSUPP | libc::EINVAL | libc::EPERM | libc::EINTR) => {
            Ok(false)
        }
        _ => Err(err),
    }
}

impl Default for LinuxNativeCopier {
    fn default() -> Self {
        Self::new()
    }
}

/// Opens a destination folder with the kernel refusing a symlink in ANY component of the path
/// (`openat2` + `RESOLVE_NO_SYMLINKS`, Linux 5.6+): one call instead of one `lstat` per component,
/// and what is created through the handle cannot be redirected by a link swapped in later.
/// `Ok(None)`: kernel without `openat2`.
pub fn open_dir_no_symlinks(path: &Path) -> io::Result<Option<File>> {
    open_dir_at(libc::AT_FDCWD, path, libc::RESOLVE_NO_SYMLINKS)
}

fn open_dir_at(dir_fd: libc::c_int, path: &Path, resolve: u64) -> io::Result<Option<File>> {
    use std::os::fd::FromRawFd;
    let c_path = path_to_cstring(path)?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = resolve;
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            dir_fd,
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
pub fn open_dir_beneath(dir: &Path, roots: &[std::path::PathBuf]) -> io::Result<Option<File>> {
    open_dir_beneath_raw(dir, roots).map_err(|err| {
        if matches!(err.raw_os_error(), Some(libc::ELOOP | libc::EXDEV)) {
            io::Error::new(io::ErrorKind::InvalidInput, t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."))
        } else {
            err
        }
    })
}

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
    open_dir_at(
        root_fd.as_raw_fd(),
        rel,
        libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS,
    )
}

/// Gives the finished unnamed file its `name` inside `dir`. Atomic, and never replaces an
/// existing entry (`EEXIST`).
pub fn publish_tmpfile(file: &File, dir: &File, name: &std::ffi::OsStr) -> io::Result<()> {
    let c_name = entry_name(name)?;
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

#[cfg(test)]
mod range_tests {
    use super::*;
    #[test]
    fn sparse_copy_preserves_offsets_and_counts_holes_once() {
        use std::os::unix::fs::FileExt;
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("esparso");
        let output = dir.path().join("copia");
        let len = 3 * 1024 * 1024 + 19;
        let src = File::create(&input).unwrap();
        src.set_len(len).unwrap();
        src.write_all_at(b"abc", 8192).unwrap();
        src.write_all_at(b"fim", len - 8192).unwrap();
        drop(src);
        let mut written = 0;
        LinuxNativeCopier::new()
            .copy_sparse(
                &mut File::open(&input).unwrap(),
                &mut File::create(&output).unwrap(),
                len,
                true,
                &CancelToken::new(),
                &mut |n| {
                    written += n;
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(written, len);
        assert_eq!(fs::read(input).unwrap(), fs::read(output).unwrap());
    }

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
        pipeline::copy(
            &f,
            &out,
            0,
            data.len() as u64,
            &CancelToken::new(),
            &mut |n| {
                bytes += n;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(bytes, data.len() as u64);
        assert_eq!(fs::read(dst).unwrap(), data);
        let token = CancelToken::new();
        token.cancel();
        assert!(pipeline::copy(&f, &out, 0, 10, &token, &mut |_| panic!()).is_err());
    }
}
