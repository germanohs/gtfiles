//! Cópia no Linux: clone instantâneo quando o volume permite, senão a transferência mais rápida
//! que o kernel aceita, em um arquivo sem nome que só aparece na pasta quando está completo.
mod entries;
mod extent;
mod kio;
mod pipeline;

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub use self::entries::{
    open_dir_beneath, open_dir_no_symlinks, publish_tmpfile, rename_noreplace,
};
use super::fs_ops;
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
pub(crate) use crate::platform::unix_copier::*;

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // copy_file_range e sendfile
const FALLBACK_BUF_SIZE: usize = 1024 * 1024; // 1 MiB reusable worker buffer
const SEQUENTIAL_MIN: u64 = 64 * 1024;
const LARGE_TRANSFER: u64 = 32 << 20;
const BTRFS_BATCH_MIN: u64 = 32 << 20;
const PIPELINE_MIN: u64 = 256 << 20;
const WRITEBACK_STEP: u64 = 2 << 20;
const LARGE_FILE_THRESHOLD: u64 = 1024 * 1024 * 1024; // 1 GiB page-cache eviction hint

// Linux FICLONE ioctl number (`_IOW(0x94, 9, int)` = 0x40049409)
const FICLONE: libc::c_ulong = 0x4004_9409;

pub type NativeCopier = LinuxNativeCopier;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BtrfsBatch {
    Off,
    TwoReaders,
    Sendfile,
}

/// Reusable Linux high-performance native file copier (one instance per worker thread).
/// Combines:
/// - `O_NOFOLLOW` + `flock(LOCK_SH)` source integrity guard
/// - `FICLONE` CoW reflink (instant zero-copy on Btrfs / XFS / bcachefs when on same volume)
/// - `copy_file_range(2)` in 4 MiB chunks (kernel-space copy, zero userspace bounce)
/// - Overlapped reads or `sendfile(2)` between local filesystems
/// - Sparse hole preservation (`SEEK_DATA` / `SEEK_HOLE`)
/// - Optional early writeback and data sync for large local transfers
/// - `posix_fadvise(POSIX_FADV_DONTNEED)` cache hint for >= 1 GiB files
/// - Nanosecond timestamp (`futimens`), permission (`fchmod`), and `user.*` xattr preservation
/// - New files written unnamed (`O_TMPFILE`) and named with `linkat` only when complete; the
///   classic path (other filesystems, replacing a file) uses a temporary name and `renameat2`
pub struct LinuxNativeCopier {
    /// A cópia sequencial usa o primeiro. A leitura antecipada usa dois ou três.
    buffers: pipeline::Buffers,
    /// Há uma vaga para adiantar a leitura de um arquivo isolado.
    pub parallel_ranges: bool,
    batch: BtrfsBatch,
    /// Antecipa a gravação em disco e espera os dados antes de publicar o arquivo.
    pub continuous_write: bool,
    /// A operação comum de cópia nunca exclui os arquivos de origem.
    pub(crate) keep_source: bool,
    /// `false` once `O_TMPFILE` + `linkat` proved unavailable here (filesystem, kernel or no `/proc`).
    tmpfile: bool,
    pub(in crate::platform) dest_dir: crate::platform::files::DestinationDir,
}

impl LinuxNativeCopier {
    pub fn new() -> Self {
        Self {
            buffers: Default::default(),
            parallel_ranges: false,
            batch: BtrfsBatch::Off,
            continuous_write: false,
            keep_source: false,
            // `linkat` of an unnamed file: the direct form works for unprivileged processes only on
            // recent kernels; older ones need the `/proc/self/fd` form, so without `/proc` stay off.
            tmpfile: Path::new("/proc/self/fd").is_dir(),
            dest_dir: Default::default(),
        }
    }

    pub fn tmpfile_enabled(&self) -> bool {
        self.tmpfile
    }

    /// O orçamento já desconta outras operações. Cada leitor adicional ocupa uma vaga.
    pub(crate) fn configure_parallelism(
        &mut self,
        mut sizes: impl ExactSizeIterator<Item = u64>,
        workers: usize,
        budget: usize,
    ) {
        self.parallel_ranges = sizes.len() == 1 && budget > 1;
        // Bastam os três primeiros itens da fila. Uma transferência grande
        // acompanhada de arquivos pequenos não deve ativar o ajuste de lote.
        self.batch = match (sizes.len(), workers) {
            (2, 2) if budget >= 4 && sizes.all(|n| n >= PIPELINE_MIN) => BtrfsBatch::TwoReaders,
            (3.., 3..) if Self::balanced_batch(sizes) => BtrfsBatch::Sendfile,
            _ => BtrfsBatch::Off,
        };
    }

    fn balanced_batch(sizes: impl Iterator<Item = u64>) -> bool {
        // Se um arquivo domina o lote, antecipar a escrita pode atrasar
        // o executor que continua sozinho no fim da cópia.
        let (smallest, largest) = sizes
            .take(3)
            .fold((u64::MAX, 0), |(min, max), n| (min.min(n), max.max(n)));
        smallest >= BTRFS_BATCH_MIN && smallest >= largest.div_ceil(2)
    }

    /// Copy into an unnamed file (`O_TMPFILE`) inside `dir`; `publish_tmpfile` names it
    /// afterwards (`_name` is for systems where the file has to be born with its name). Nothing
    /// shows up in the folder before that and nothing is left behind if the copy fails or the
    /// process dies. `Ok(None)`: no `O_TMPFILE` here, nothing was done.
    pub fn copy_to_tmpfile<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dir: &File,
        _name: &OsStr,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<Option<File>>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        if !self.tmpfile {
            return Ok(None);
        }
        // SAFETY: `dir` está aberto e o nome termina em NUL.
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
        // SAFETY: o descritor acabou de ser aberto e passa a pertencer ao File.
        let mut dst_file = unsafe { File::from_raw_fd(fd) };
        self.fill(src_file, src_meta, &mut dst_file, cancel, on_written, None)?;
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
        path: Option<&Path>,
    ) -> io::Result<()>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let src_fd = src_file.as_raw_fd();
        let dst_fd = dst_file.as_raw_fd();
        let mode = src_meta.mode & 0o777;
        let remote = kio::prepare(dst_file, path, mode)?;

        let length = src_meta.len;
        if length > 0 {
            self.copy_content(src_file, dst_file, length, cancel, on_written)?;
        }

        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }

        // For >= 1 GiB files, ask the kernel to release clean cache pages.
        if length >= LARGE_FILE_THRESHOLD {
            // SAFETY: os dois descritores estão abertos, e isto é só uma dica ao cache.
            unsafe {
                libc::posix_fadvise(src_fd, 0, 0, libc::POSIX_FADV_DONTNEED);
                libc::posix_fadvise(dst_fd, 0, 0, libc::POSIX_FADV_DONTNEED);
            }
        }

        // Copy user.* extended attributes (Linux equivalent of NTFS Alternate Data Streams).
        copy_user_xattrs(src_fd, dst_fd);

        let metadata = preserve_metadata(dst_fd, src_meta, mode);
        if remote {
            kio::finish(dst_file, length, mode, self.keep_source, metadata)
        } else {
            metadata
        }
    }

    fn copy_content<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        length: u64,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        // Fast path 1: instant CoW reflink on Btrfs / XFS / bcachefs. Across devices or on other
        // filesystems the kernel refuses it (EXDEV / EOPNOTSUPP) and the stream copy takes over.
        // SAFETY: FICLONE recebe o descritor de origem por valor, e os dois estão abertos.
        if unsafe { libc::ioctl(dst_file.as_raw_fd(), FICLONE, src_file.as_raw_fd()) } == 0 {
            return on_written(length);
        }
        // Arquivos pequenos cabem numa leitura, sem dica de leitura antecipada.
        if length >= SEQUENTIAL_MIN {
            fs_ops::hint_sequential_read(src_file);
        }
        let continuous = self.continuous_write
            && length >= LARGE_TRANSFER
            && fs_ops::is_local_disk(src_file)
            && fs_ops::is_local_disk(dst_file);
        // Check if the file is sparse (allocated blocks < logical length).
        let is_sparse = length >= SEQUENTIAL_MIN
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
        Ok(())
    }
}

impl Default for LinuxNativeCopier {
    fn default() -> Self {
        Self::new()
    }
}

/// Datas antes das permissões, que podem retirar a escrita. O modo já
/// exclui setuid e setgid.
fn preserve_metadata(fd: libc::c_int, source: &FileSnapshot, mode: u32) -> io::Result<()> {
    set_fd_times(
        fd,
        source.atime_sec,
        source.atime_nsec,
        source.mtime_sec,
        source.mtime_nsec,
    )?;
    // SAFETY: o arquivo está aberto e a chamada não usa memória do processo.
    if unsafe { libc::fchmod(fd, mode) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Copies `user.*` extended attributes from source fd to destination fd (best-effort on filesystems without xattr).
fn copy_user_xattrs(src_fd: libc::c_int, dst_fd: libc::c_int) {
    // SAFETY: com tamanho zero o kernel só informa quantos bytes a lista ocupa.
    let size = unsafe { libc::flistxattr(src_fd, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return;
    }
    let mut names = vec![0u8; size as usize];
    // SAFETY: `names` tem o tamanho informado.
    let actual =
        unsafe { libc::flistxattr(src_fd, names.as_mut_ptr() as *mut libc::c_char, names.len()) };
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
        // SAFETY: `c_name` termina em NUL, e com tamanho zero o kernel só informa o tamanho do valor.
        let val_len = unsafe { libc::fgetxattr(src_fd, c_name.as_ptr(), std::ptr::null_mut(), 0) };
        if val_len < 0 {
            continue;
        }
        let mut val = vec![0u8; val_len as usize];
        // SAFETY: `c_name` termina em NUL e `val` tem o tamanho informado.
        let got = unsafe {
            libc::fgetxattr(
                src_fd,
                c_name.as_ptr(),
                val.as_mut_ptr() as *mut libc::c_void,
                val.len(),
            )
        };
        if got >= 0 {
            // SAFETY: `c_name` termina em NUL e `val` tem `got` bytes preenchidos.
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
mod tests;
