//! Operações por descritor usadas na cópia no Linux.
use std::ffi::{CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::core::file_snapshot::FileSnapshot;
pub use crate::platform::files::cancelled_error;

fn map_open_source_error(err: io::Error) -> io::Error {
    match err.raw_os_error() {
        Some(libc::ELOOP) => io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Link ou junção ignorado; não é percorrido.",
                "Link or junction skipped; it is not traversed."
            ),
        ),
        // With O_NONBLOCK a lease held by another process answers EWOULDBLOCK instead of waiting.
        Some(libc::EWOULDBLOCK) => io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!(
                "O arquivo de origem está bloqueado por outro processo.",
                "The source file is locked by another process."
            ),
        ),
        _ => err,
    }
}

fn lock_source_shared(file: &File) -> io::Result<()> {
    // Advisory shared lock prevents cooperative writers while allowing concurrent readers.
    // SAFETY: `file` está aberto durante a chamada.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                t!(
                    "O arquivo de origem está bloqueado por outro processo.",
                    "The source file is locked by another process."
                ),
            ));
        }
        // Ignore ENOSYS / EOPNOTSUPP on filesystems without flock support.
    }
    Ok(())
}

/// Abre uma pasta de origem apenas para resolver filhos via `openat`, evitando caminhar
/// todo o prefixo do caminho no VFS para cada arquivo de um lote na mesma pasta.
pub(crate) fn open_source_dir(path: &Path) -> io::Result<File> {
    let c = path_to_cstring(path)?;
    // SAFETY: `c` termina em NUL; `O_PATH | O_DIRECTORY | O_CLOEXEC` não lê conteúdo.
    let fd = unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_PATH | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: descritor recém-aberto passa a pertencer a `File`.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Abre apenas para dica de leitura antecipada (`POSIX_FADV_WILLNEED`), sem trava `flock`,
/// sem seguir links e sem bloquear em FIFOs.
pub(crate) fn open_source_prefetch_at(dir: &File, name: &OsStr) -> io::Result<File> {
    let c_name = entry_name(name)?;
    // SAFETY: `dir` está aberto e `c_name` termina em NUL.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: descritor recém-aberto passa a pertencer a `File`.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Variante por caminho completo de [`open_source_prefetch_at`].
pub(crate) fn open_source_prefetch(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

/// Opens a source regular file inside an already-open `dir` (`openat`) without following
/// symlinks on the leaf, and acquires a shared `flock`.
pub(crate) fn open_source_at(dir: &File, name: &OsStr) -> io::Result<File> {
    let c_name = entry_name(name)?;
    // SAFETY: `dir` está aberto e `c_name` termina em NUL.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(map_open_source_error(io::Error::last_os_error()));
    }
    // SAFETY: descritor recém-aberto passa a pertencer a `File`.
    let file = unsafe { File::from_raw_fd(fd) };
    lock_source_shared(&file)?;
    Ok(file)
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
        .map_err(map_open_source_error)?;
    lock_source_shared(&file)?;
    Ok(file)
}

pub(super) fn entry_name(name: &OsStr) -> io::Result<CString> {
    path_to_cstring(Path::new(name))
}

/// `lstat` of `name` inside `dir`, without resolving the rest of the path again.
pub fn stat_at(dir: &File, name: &OsStr) -> io::Result<libc::stat> {
    let c_name = entry_name(name)?;
    // SAFETY: `stat` só tem inteiros, e zero é um valor válido.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `dir` está aberto, `c_name` termina em NUL e `st` é um buffer do tamanho certo.
    if unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(st)
}

/// Mesmo retrato de `file_snapshot_from_metadata`, relativo à pasta já conferida.
pub(crate) fn snapshot_at(dir: &File, name: &OsStr) -> io::Result<FileSnapshot> {
    let st = stat_at(dir, name)?;
    Ok(FileSnapshot {
        dev: st.st_dev,
        ino: st.st_ino,
        len: st.st_size as u64,
        mtime_sec: st.st_mtime,
        mtime_nsec: st.st_mtime_nsec,
        atime_sec: st.st_atime,
        atime_nsec: st.st_atime_nsec,
        mode: st.st_mode,
        read_only: st.st_mode & 0o200 == 0,
    })
}

/// Removes the file `name` inside `dir` (never a folder, never through a link: `unlinkat` acts on the entry).
pub fn unlink_at(dir: &File, name: &OsStr) -> io::Result<()> {
    remove_at(dir, name, 0)
}

/// Remove apenas uma pasta vazia. O kernel recusa links mesmo se o nome mudar após a varredura.
pub(crate) fn remove_directory_at(dir: &File, name: &OsStr) -> io::Result<()> {
    remove_at(dir, name, libc::AT_REMOVEDIR)
}

fn remove_at(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<()> {
    let c_name = entry_name(name)?;
    // SAFETY: o descritor está aberto e a string C permanece válida durante a chamada.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Removes the file `name` inside `dir` if it still is the one of the scan (`expected`): same
/// inode, size and date (a file swapped for another with the same size and date is preserved
/// too). A link only when the scan saw that link; write permission on `dir` is enforced by the
/// kernel.
pub fn remove_file_at_checked(dir: &File, name: &OsStr, expected: &FileSnapshot) -> io::Result<()> {
    check_file_at(dir, name, expected)?;
    unlink_at(dir, name)
}

pub(crate) fn check_file_at(dir: &File, name: &OsStr, expected: &FileSnapshot) -> io::Result<()> {
    let current = snapshot_at(dir, name)?;
    if current.is_link() && !expected.is_link() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Link ou junção ignorado; não é percorrido.",
                "Link or junction skipped; it is not traversed."
            ),
        ));
    }
    if (current.dev, current.ino) != (expected.dev, expected.ino)
        || !current.matches_content(expected)
    {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
    }
    Ok(())
}

/// Creates the folder `name` inside `dir` (mode 0777 minus umask, like `create_dir`).
pub fn make_dir_at(dir: &File, name: &OsStr) -> io::Result<()> {
    let c_name = entry_name(name)?;
    // SAFETY: `dir` está aberto e `c_name` termina em NUL.
    if unsafe { libc::mkdirat(dir.as_raw_fd(), c_name.as_ptr(), 0o777) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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
    // SAFETY: `times` tem os dois registros que a chamada lê.
    let rc = unsafe { libc::futimens(fd, times.as_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn path_to_cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Caminho contém byte nulo.", "Path contains a null byte."),
        )
    })
}
