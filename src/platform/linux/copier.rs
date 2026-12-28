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
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;

pub use self::entries::{
    open_dir_beneath, open_dir_no_symlinks, publish_tmpfile, rename_noreplace,
};
use super::fs_ops;
use super::storage_topology::CopyTopology;
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
pub(crate) use crate::platform::unix_copier::*;

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // copy_file_range e sendfile
const FALLBACK_BUF_SIZE: usize = 1024 * 1024; // 1 MiB reusable worker buffer
const SEQUENTIAL_MIN: u64 = 64 * 1024;
const FALLOCATE_MIN: u64 = 16 << 20;
const LARGE_TRANSFER: u64 = 32 << 20;
const BTRFS_BATCH_MIN: u64 = 32 << 20;
const STRIPED_MIN: u64 = 64 << 20;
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
/// - Overlapped reads, parallel striped copy for dominant huge files, or `sendfile(2)` between local filesystems
/// - `fallocate(FALLOC_FL_KEEP_SIZE)` contiguous preallocation on ext4 / XFS / F2FS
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
    /// Número de faixas paralelas para arquivos gigantes dominantes (>= 64 MiB); 1 desliga.
    pub(crate) stripe_workers: usize,
    /// Em mesmo volume sem reflink (ext4 → ext4), pula `copy_file_range` em arquivos grandes.
    pub(crate) bypass_same_fs_cfr: bool,
    batch: BtrfsBatch,
    /// Antecipa a gravação em disco e espera os dados antes de publicar o arquivo.
    pub continuous_write: bool,
    /// A operação comum de cópia nunca exclui os arquivos de origem.
    pub(crate) keep_source: bool,
    /// `false` once `O_TMPFILE` + `linkat` proved unavailable here (filesystem, kernel or no `/proc`).
    tmpfile: bool,
    /// Cache de `st_dev` de origem sem suporte a reflink contra o destino atual.
    no_reflink_src_dev: Option<u64>,
    /// Cache de `st_dev` de origem que já respondeu EXDEV em `copy_file_range`.
    cfr_exdev_src_dev: Option<u64>,
    /// Cache de `st_dev` de origem sem suporte a xattrs (`EOPNOTSUPP`).
    no_xattr_src_dev: Option<u64>,
    /// Dicas pré-sondadas da topologia (evitam `fstatfs` repetido por arquivo).
    pub(super) dst_is_btrfs: Option<bool>,
    pub(super) dst_allows_fallocate: Option<bool>,
    pub(super) local_disk_pair: Option<bool>,
    pub(in crate::platform) dest_dir: crate::platform::files::DirCache,
}

impl LinuxNativeCopier {
    pub fn new() -> Self {
        Self {
            buffers: Default::default(),
            parallel_ranges: false,
            stripe_workers: 1,
            bypass_same_fs_cfr: false,
            batch: BtrfsBatch::Off,
            continuous_write: false,
            keep_source: false,
            // `linkat` of an unnamed file: the direct form works for unprivileged processes only on
            // recent kernels; older ones need the `/proc/self/fd` form, so without `/proc` stay off.
            tmpfile: Path::new("/proc/self/fd").is_dir(),
            no_reflink_src_dev: None,
            cfr_exdev_src_dev: None,
            no_xattr_src_dev: None,
            dst_is_btrfs: None,
            dst_allows_fallocate: None,
            local_disk_pair: None,
            dest_dir: Default::default(),
        }
    }

    /// Aplica a topologia já sondada para pular chamadas `FICLONE`, `copy_file_range` e `fstatfs`
    /// sabidamente inválidas entre esta origem e este destino.
    pub(crate) fn apply_topology(&mut self, topology: CopyTopology) {
        self.dst_is_btrfs = Some(topology.is_btrfs_dst());
        self.dst_allows_fallocate = Some(topology.dst.fs.allows_fallocate());
        self.local_disk_pair =
            Some(topology.src.fs.is_local_disk() && topology.dst.fs.is_local_disk());
        self.bypass_same_fs_cfr = topology.bypass_same_fs_cfr_for_large();
        if !topology.reflink_possible {
            self.no_reflink_src_dev = Some(topology.src.st_dev);
        }
        if !topology.cfr_same_fs {
            self.cfr_exdev_src_dev = Some(topology.src.st_dev);
        }
    }

    pub(super) fn is_cfr_exdev_known(&self, src_dev: Option<u64>) -> bool {
        src_dev.is_some() && self.cfr_exdev_src_dev == src_dev
    }

    pub(super) fn mark_cfr_exdev(&mut self, src_dev: Option<u64>) {
        if let Some(dev) = src_dev {
            self.cfr_exdev_src_dev = Some(dev);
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

    /// Grava bytes já lidos e validados pelo pipeline de arquivos pequenos em um `O_TMPFILE`
    /// dentro de `dir`, preservando xattrs, datas e permissões. `Ok(None)`: destino sem `O_TMPFILE`.
    pub(crate) fn write_preloaded_to_tmpfile(
        &mut self,
        data: &[u8],
        xattrs: &[(CString, Vec<u8>)],
        src_meta: &FileSnapshot,
        dir: &File,
        cancel: &CancelToken,
    ) -> io::Result<Option<File>> {
        if !self.tmpfile {
            return Ok(None);
        }
        if cancel.is_cancelled() {
            return Err(cancelled_error());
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
            if matches!(
                err.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL | libc::ENOSYS)
            ) {
                self.tmpfile = false;
                return Ok(None);
            }
            return Err(err);
        }
        // SAFETY: descritor recém-aberto passa a pertencer a `File`.
        let dst_file = unsafe { File::from_raw_fd(fd) };
        if !data.is_empty() {
            dst_file.write_all_at(data, 0)?;
        }
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        if !xattrs.is_empty() {
            write_user_xattrs(dst_file.as_raw_fd(), xattrs);
        }
        preserve_metadata(dst_file.as_raw_fd(), src_meta, src_meta.mode & 0o777)?;
        Ok(Some(dst_file))
    }

    /// Grava bytes já lidos em um caminho temporário comum (fallback quando `O_TMPFILE` não existe).
    pub(crate) fn write_preloaded_to_new_file(
        &mut self,
        data: &[u8],
        xattrs: &[(CString, Vec<u8>)],
        src_meta: &FileSnapshot,
        path: &Path,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let dst_file = File::options()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .mode(0o600)
            .open(path)?;
        if !data.is_empty() {
            dst_file.write_all_at(data, 0)?;
        }
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        if !xattrs.is_empty() {
            write_user_xattrs(dst_file.as_raw_fd(), xattrs);
        }
        preserve_metadata(dst_file.as_raw_fd(), src_meta, src_meta.mode & 0o777)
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
        self.copy_to_tmpfile_with_blocks(src_file, src_meta, None, dir, cancel, on_written)
    }

    /// Variante interna que reaproveita `st_blocks` já obtido em `open_checked`, evitando um
    /// segundo `fstat` por arquivo para checar esparsidade.
    pub(crate) fn copy_to_tmpfile_with_blocks<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        src_blocks: Option<u64>,
        dir: &File,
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
        self.fill_inner(
            src_file,
            src_meta,
            src_blocks,
            &mut dst_file,
            cancel,
            on_written,
            None,
        )?;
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
        self.fill_inner(src_file, src_meta, None, dst_file, cancel, on_written, path)
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_inner<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        src_blocks: Option<u64>,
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
        let src_dev = (src_meta.dev != 0).then_some(src_meta.dev);

        let length = src_meta.len;
        if length > 0 {
            self.copy_content(
                src_file, dst_file, length, src_dev, src_blocks, cancel, on_written,
            )?;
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
        if src_dev.is_none() || self.no_xattr_src_dev != src_dev {
            let mut unsupported = false;
            copy_user_xattrs(src_fd, dst_fd, &mut unsupported);
            if unsupported {
                self.no_xattr_src_dev = src_dev;
            }
        }

        let metadata = preserve_metadata(dst_fd, src_meta, mode);
        if remote {
            kio::finish(dst_file, length, mode, self.keep_source, metadata)
        } else {
            metadata
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_content<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        length: u64,
        src_dev: Option<u64>,
        src_blocks: Option<u64>,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        // Fast path 1: instant CoW reflink on Btrfs / XFS / bcachefs. Across devices or on other
        // filesystems the kernel refuses it (EXDEV / EOPNOTSUPP) and we remember that for the pair.
        if src_dev.is_none() || self.no_reflink_src_dev != src_dev {
            // SAFETY: FICLONE recebe o descritor de origem por valor, e os dois estão abertos.
            if unsafe { libc::ioctl(dst_file.as_raw_fd(), FICLONE, src_file.as_raw_fd()) } == 0 {
                return on_written(length);
            }
            let err = io::Error::last_os_error();
            if matches!(
                err.raw_os_error(),
                Some(libc::EXDEV | libc::EOPNOTSUPP | libc::EINVAL | libc::ENOSYS)
            ) && let Some(dev) = src_dev
            {
                self.no_reflink_src_dev = Some(dev);
            }
        }
        // Arquivos pequenos cabem numa leitura, sem dica de leitura antecipada.
        if length >= SEQUENTIAL_MIN {
            fs_ops::hint_sequential_read(src_file);
        }
        let continuous = self.continuous_write
            && length >= LARGE_TRANSFER
            && self.local_disk_pair.unwrap_or_else(|| {
                fs_ops::is_local_disk(src_file) && fs_ops::is_local_disk(dst_file)
            });
        // Check if the file is sparse (allocated blocks < logical length).
        let is_sparse = length >= SEQUENTIAL_MIN
            && match src_blocks {
                Some(blocks) => blocks.saturating_mul(512) < length,
                None => src_file.metadata().is_ok_and(|m| m.blocks() * 512 < length),
            };

        if is_sparse {
            self.copy_sparse(
                src_file, dst_file, length, continuous, src_dev, cancel, on_written,
            )?;
        } else {
            // Pré-alocação contígua em ext4/XFS/F2FS reduz fragmentação e acelera escrita grande.
            // Nunca em Btrfs (desativaria compressão zstd) nem em esparsos.
            if length >= FALLOCATE_MIN
                && self
                    .dst_allows_fallocate
                    .unwrap_or_else(|| fs_ops::allows_fallocate_file(dst_file))
            {
                fs_ops::preallocate_keep_size(dst_file, length);
            }
            self.copy_extent(
                src_file,
                dst_file,
                0..length,
                continuous,
                src_dev,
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

/// Lê atributos estendidos `user.*` de `src_fd` sem alocar nada quando não existem.
pub(crate) fn read_user_xattrs(
    src_fd: libc::c_int,
    unsupported: &mut bool,
) -> Vec<(CString, Vec<u8>)> {
    // SAFETY: com tamanho zero o kernel só informa quantos bytes a lista ocupa.
    let size = unsafe { libc::flistxattr(src_fd, std::ptr::null_mut(), 0) };
    if size <= 0 {
        if size < 0
            && matches!(
                io::Error::last_os_error().raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::ENOSYS)
            )
        {
            *unsupported = true;
        }
        return Vec::new();
    }
    let mut names = vec![0u8; size as usize];
    // SAFETY: `names` tem o tamanho informado.
    let actual =
        unsafe { libc::flistxattr(src_fd, names.as_mut_ptr() as *mut libc::c_char, names.len()) };
    if actual <= 0 {
        return Vec::new();
    }
    names.truncate(actual as usize);
    let mut out = Vec::new();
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
            val.truncate(got as usize);
            out.push((c_name, val));
        }
    }
    out
}

pub(crate) fn write_user_xattrs(dst_fd: libc::c_int, xattrs: &[(CString, Vec<u8>)]) {
    for (c_name, val) in xattrs {
        // SAFETY: `c_name` termina em NUL e `val` tem `val.len()` bytes válidos.
        unsafe {
            libc::fsetxattr(
                dst_fd,
                c_name.as_ptr(),
                val.as_ptr() as *const libc::c_void,
                val.len(),
                0,
            );
        }
    }
}

/// Copies `user.*` extended attributes from source fd to destination fd (best-effort on filesystems without xattr).
fn copy_user_xattrs(src_fd: libc::c_int, dst_fd: libc::c_int, unsupported: &mut bool) {
    let xattrs = read_user_xattrs(src_fd, unsupported);
    if !xattrs.is_empty() {
        write_user_xattrs(dst_fd, &xattrs);
    }
}

#[cfg(test)]
mod tests;
