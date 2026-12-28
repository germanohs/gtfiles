//! Pastas abertas sem seguir links e o nome final dos arquivos prontos.
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::platform::unix_copier::{entry_name, path_to_cstring};

/// Em kernels antigos sem `linkat(AT_EMPTY_PATH)` para usuário comum, pula direto para `/proc/self/fd`.
static LINKAT_EMPTY_PATH_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

/// Opens a destination folder with the kernel refusing a symlink in ANY component of the path
/// (`openat2` + `RESOLVE_NO_SYMLINKS`, Linux 5.6+): one call instead of one `lstat` per component,
/// and what is created through the handle cannot be redirected by a link swapped in later.
/// `Ok(None)`: kernel without `openat2`.
pub fn open_dir_no_symlinks(path: &Path) -> io::Result<Option<File>> {
    open_dir_at(libc::AT_FDCWD, path, libc::RESOLVE_NO_SYMLINKS)
}

fn open_dir_at(dir_fd: libc::c_int, path: &Path, resolve: u64) -> io::Result<Option<File>> {
    let c_path = path_to_cstring(path)?;
    // SAFETY: `open_how` só tem inteiros, e o kernel pede zero no que não for usado.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC) as u64;
    how.resolve = resolve;
    // SAFETY: `c_path` termina em NUL e o tamanho informado é o de `how`.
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
        return if matches!(err.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) {
            Ok(None)
        } else {
            Err(err)
        };
    }
    // SAFETY: o descritor acabou de ser aberto e passa a pertencer ao File.
    Ok(Some(unsafe { File::from_raw_fd(fd as libc::c_int) }))
}

/// Opens folder `dir` for deleting inside it. When `dir` is a selected `root` or lies under one,
/// the root is opened as usual (its own ancestors may be links, as today) and the rest of the
/// way is resolved by the kernel with no link and no escape (`RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`):
/// a folder swapped for a link after the scan cannot send the deletion elsewhere.
/// `Ok(None)`: kernel without `openat2`. A folder swapped for a link gives the "link skipped" error.
pub fn open_dir_beneath(dir: &Path, roots: &[PathBuf]) -> io::Result<Option<File>> {
    open_dir_beneath_raw(dir, roots).map_err(|err| {
        if matches!(err.raw_os_error(), Some(libc::ELOOP | libc::EXDEV)) {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Link ou junção ignorado; não é percorrido.",
                    "Link or junction skipped; it is not traversed."
                ),
            )
        } else {
            err
        }
    })
}

fn open_dir_beneath_raw(dir: &Path, roots: &[PathBuf]) -> io::Result<Option<File>> {
    let open_plain = |path: &Path, nofollow: libc::c_int| -> io::Result<File> {
        let c = path_to_cstring(path)?;
        // SAFETY: `c` termina em NUL.
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC | nofollow,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: o descritor acabou de ser aberto e passa a pertencer ao File.
        Ok(unsafe { File::from_raw_fd(fd) })
    };
    let Some(root) = roots
        .iter()
        .filter(|r| dir.starts_with(r))
        .max_by_key(|r| r.as_os_str().len())
    else {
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
pub fn publish_tmpfile(file: &File, dir: &File, name: &OsStr) -> io::Result<()> {
    let c_name = entry_name(name)?;
    if !LINKAT_EMPTY_PATH_UNSUPPORTED.load(Ordering::Relaxed) {
        // Direct form first: recent kernels accept it for a file this process opened itself; older
        // ones want a capability and answer ENOENT, and then the `/proc` form below does the job.
        // SAFETY: os dois descritores estão abertos e os nomes terminam em NUL.
        let rc = unsafe {
            libc::linkat(
                file.as_raw_fd(),
                c"".as_ptr(),
                dir.as_raw_fd(),
                c_name.as_ptr(),
                libc::AT_EMPTY_PATH,
            )
        };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::ENOENT) {
            return Err(err);
        }
        LINKAT_EMPTY_PATH_UNSUPPORTED.store(true, Ordering::Relaxed);
    }
    let mut path_buf = [0u8; 40];
    let mut cursor = &mut path_buf[..];
    write!(cursor, "/proc/self/fd/{}\0", file.as_raw_fd())
        .map_err(|_| io::Error::other("proc fd path overflow"))?;
    // SAFETY: `dir` está aberto e `path_buf` e `c_name` terminam em NUL.
    let rc = unsafe {
        libc::linkat(
            libc::AT_FDCWD,
            path_buf.as_ptr().cast(),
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
    // SAFETY: os dois caminhos terminam em NUL.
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
