//! Transferência dos dados: `copy_file_range`, `sendfile`, leitura adiantada, faixas paralelas
//! ou buffer comum, conforme o que o kernel e a topologia do disco aceitam entre as duas pontas.
use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::ops::Range;
use std::os::fd::AsRawFd;

use super::{
    BTRFS_BATCH_MIN, BtrfsBatch, CHUNK_SIZE, FALLBACK_BUF_SIZE, LARGE_FILE_THRESHOLD,
    LARGE_TRANSFER, LinuxNativeCopier, PIPELINE_MIN, SEQUENTIAL_MIN, STRIPED_MIN, WRITEBACK_STEP,
    pipeline,
};
use crate::core::operation_progress::CancelToken;
use crate::platform::files::cancelled_error;
use crate::platform::linux::fs_ops;

impl LinuxNativeCopier {
    pub(super) fn read_layout(
        &self,
        dst: &File,
        remaining: u64,
        across_local_fs: bool,
        continuous: bool,
    ) -> Option<pipeline::Layout> {
        let pair = self.batch == BtrfsBatch::TwoReaders;
        let dst_btrfs = self
            .dst_is_btrfs
            .unwrap_or_else(|| fs_ops::is_btrfs_file(dst));
        if (self.parallel_ranges || pair)
            && across_local_fs
            && remaining >= PIPELINE_MIN
            && dst_btrfs
        {
            return Some(pipeline::Layout::Btrfs {
                probe_disk: !continuous && (pair || remaining >= LARGE_FILE_THRESHOLD),
            });
        }
        let dst_fast_non_btrfs = self
            .dst_allows_fallocate
            .unwrap_or_else(|| fs_ops::allows_fallocate_file(dst));
        if self.parallel_ranges
            && across_local_fs
            && remaining >= LARGE_TRANSFER
            && dst_fast_non_btrfs
        {
            return Some(pipeline::Layout::FastStream {
                probe_disk: !continuous && remaining >= PIPELINE_MIN,
            });
        }
        let min = if continuous || across_local_fs {
            LARGE_TRANSFER
        } else {
            PIPELINE_MIN
        };
        (self.parallel_ranges && remaining >= min).then_some(pipeline::Layout::Standard)
    }

    /// Intervalo contínuo de dados, tanto para um arquivo comum quanto entre lacunas.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy_extent(
        &mut self,
        src: &mut File,
        dst: &mut File,
        range: Range<u64>,
        continuous: bool,
        src_dev: Option<u64>,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut pos = range.start;
        let remaining = range.end.saturating_sub(pos);
        if remaining == 0 {
            return Ok(());
        }
        // Em mesmo volume não-reflink (ex.: ext4 → ext4), `copy_file_range` serializa leitura e
        // gravação em uma única thread. Para arquivos grandes com vagas extras, faixas/pipeline
        // mais do que dobram a taxa do barramento.
        if self.bypass_same_fs_cfr
            && remaining >= LARGE_TRANSFER
            && (self.stripe_workers >= 2 || self.parallel_ranges)
        {
            if self.stripe_workers >= 2
                && remaining >= STRIPED_MIN
                && pipeline::copy_striped(
                    src,
                    dst,
                    pos..range.end,
                    self.stripe_workers,
                    continuous,
                    !continuous && remaining >= PIPELINE_MIN,
                    cancel,
                    on_written,
                )?
            {
                return Ok(());
            }
            let layout = pipeline::Layout::FastStream {
                probe_disk: !continuous && remaining >= PIPELINE_MIN,
            };
            let dst_fd = dst.as_raw_fd();
            let mut submitted = range.start;
            let mut written = range.start;
            let mut early_write = continuous;
            let mut report = |delta, start_early| {
                early_write |= start_early;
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
            if pipeline::copy(
                src,
                dst,
                pos..range.end,
                layout,
                &mut self.buffers,
                cancel,
                &mut report,
            )? {
                return Ok(());
            }
        }

        // Só os bytes transferidos nesta extensão entram no intervalo de gravação.
        // O progresso lógico dos buracos é tratado separadamente por copy_sparse.
        let dst_fd = dst.as_raw_fd();
        let mut writeback = WritebackTracker {
            dst_fd,
            end: range.end,
            submitted: range.start,
            written: range.start,
            early_write: continuous,
        };

        // Se já sabemos que `copy_file_range` devolve EXDEV entre esta origem e destino,
        // pule a chamada de sistema desperdiçada (crítico em dezenas de milhares de pequenos).
        let skip_cfr = self.is_cfr_exdev_known(src_dev);
        let mut use_sendfile = false;
        let mut input_before = None;
        if skip_cfr {
            let across_local_fs = remaining >= SEQUENTIAL_MIN
                && (continuous
                    || self.local_disk_pair.unwrap_or_else(|| {
                        fs_ops::is_local_disk(src) && fs_ops::is_local_disk(dst)
                    }));
            if across_local_fs
                && self.stripe_workers >= 2
                && remaining >= STRIPED_MIN
                && pipeline::copy_striped(
                    src,
                    dst,
                    pos..range.end,
                    self.stripe_workers,
                    continuous,
                    !continuous && remaining >= PIPELINE_MIN,
                    cancel,
                    on_written,
                )?
            {
                return Ok(());
            }
            if let Some(layout) = self.read_layout(dst, remaining, across_local_fs, continuous)
                && pipeline::copy(
                    src,
                    dst,
                    pos..range.end,
                    layout,
                    &mut self.buffers,
                    cancel,
                    &mut |delta, start_early| {
                        writeback.record(delta, start_early, cancel, on_written)
                    },
                )?
            {
                return Ok(());
            }
            if pos > 0 {
                src.seek(SeekFrom::Start(pos))?;
                dst.seek(SeekFrom::Start(pos))?;
            }
            if across_local_fs {
                let dst_btrfs = self
                    .dst_is_btrfs
                    .unwrap_or_else(|| fs_ops::is_btrfs_file(dst));
                if !continuous
                    && self.batch == BtrfsBatch::Sendfile
                    && remaining >= BTRFS_BATCH_MIN
                    && dst_btrfs
                {
                    input_before = fs_ops::thread_input_blocks();
                }
                use_sendfile = true;
            } else {
                return crate::platform::files::copy_buffered(
                    src,
                    dst,
                    remaining,
                    self.fallback_buffer(remaining),
                    cancel,
                    &mut |delta| writeback.record(delta, false, cancel, on_written),
                );
            }
        }

        while pos < range.end {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let remaining = range.end - pos;
            let len = remaining.min(CHUNK_SIZE as u64) as usize;
            let n = if use_sendfile {
                // SAFETY: os descritores estão abertos. Os dois cursores foram posicionados ao trocar
                // de método.
                unsafe { libc::sendfile(dst_fd, src.as_raw_fd(), std::ptr::null_mut(), len) }
            } else {
                let mut from = pos as libc::loff_t;
                let mut to = from;
                // SAFETY: `from` e `to` vivem até o fim da chamada. Por serem explícitos, os
                // deslocamentos independem de SEEK_DATA e SEEK_HOLE.
                unsafe {
                    libc::copy_file_range(src.as_raw_fd(), &mut from, dst_fd, &mut to, len, 0)
                }
            };
            if n > 0 {
                pos += n as u64;
                // Compare apenas a primeira leitura deste trecho. O mesmo executor
                // pode ter acabado de copiar outro arquivo que estava fora do cache.
                let cold_start = input_before.take().is_some_and(|before| {
                    fs_ops::thread_input_blocks().is_some_and(|after| after > before)
                });
                writeback.record(n as u64, cold_start, cancel, on_written)?;
                continue;
            }
            if n == 0 {
                return Err(crate::platform::files::truncated_error());
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EXDEV | libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP) => {}
                Some(libc::EPERM) if use_sendfile => {}
                _ => return Err(err),
            }
            if !use_sendfile && err.raw_os_error() == Some(libc::EXDEV) {
                self.mark_cfr_exdev(src_dev);
            }
            // EXDEV é a recusa do kernel. Comparar st_dev aqui também afetaria
            // subvolumes Btrfs que aceitam a cópia nativa.
            let across_local_fs = !use_sendfile
                && err.raw_os_error() == Some(libc::EXDEV)
                && remaining >= SEQUENTIAL_MIN
                && (continuous
                    || self.local_disk_pair.unwrap_or_else(|| {
                        fs_ops::is_local_disk(src) && fs_ops::is_local_disk(dst)
                    }));
            if !use_sendfile
                && across_local_fs
                && self.stripe_workers >= 2
                && remaining >= STRIPED_MIN
                && pipeline::copy_striped(
                    src,
                    dst,
                    pos..range.end,
                    self.stripe_workers,
                    continuous,
                    !continuous && remaining >= PIPELINE_MIN,
                    cancel,
                    on_written,
                )?
            {
                return Ok(());
            }
            if !use_sendfile
                && let Some(layout) = self.read_layout(dst, remaining, across_local_fs, continuous)
                && pipeline::copy(
                    src,
                    dst,
                    pos..range.end,
                    layout,
                    &mut self.buffers,
                    cancel,
                    &mut |delta, start_early| {
                        writeback.record(delta, start_early, cancel, on_written)
                    },
                )?
            {
                return Ok(());
            }
            // Tanto sendfile quanto o caminho por buffer devem retomar no
            // primeiro byte pendente, inclusive após uma transferência parcial.
            // Em `pos == 0` nos descritores recém-abertos, evita 2 `lseek` por arquivo pequeno.
            if pos > 0 || range.start > 0 {
                src.seek(SeekFrom::Start(pos))?;
                dst.seek(SeekFrom::Start(pos))?;
            }
            if across_local_fs {
                let dst_btrfs = self
                    .dst_is_btrfs
                    .unwrap_or_else(|| fs_ops::is_btrfs_file(dst));
                if !continuous
                    && self.batch == BtrfsBatch::Sendfile
                    && remaining >= BTRFS_BATCH_MIN
                    && dst_btrfs
                {
                    input_before = fs_ops::thread_input_blocks();
                }
                use_sendfile = true;
                continue;
            }
            return crate::platform::files::copy_buffered(
                src,
                dst,
                remaining,
                self.fallback_buffer(remaining),
                cancel,
                &mut |delta| writeback.record(delta, false, cancel, on_written),
            );
        }
        Ok(())
    }

    /// Cresce por potências de dois e conserva a alocação entre arquivos do lote.
    pub(super) fn fallback_buffer(&mut self, remaining: u64) -> &mut [u8] {
        let buf = &mut self.buffers[0];
        let required = remaining.min(FALLBACK_BUF_SIZE as u64) as usize;
        if buf.len() < required {
            buf.resize(required.next_power_of_two(), 0);
        }
        buf
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy_sparse<F>(
        &mut self,
        src_file: &mut File,
        dst_file: &mut File,
        expected_len: u64,
        continuous: bool,
        src_dev: Option<u64>,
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
            // SAFETY: `src_fd` está aberto, e a chamada não usa memória do processo.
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
                    src_dev,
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
            // SAFETY: como na busca por SEEK_DATA acima.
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
                src_dev,
                cancel,
                on_written,
            )?;
            offset = data_end;
        }
        Ok(())
    }
}

struct WritebackTracker {
    dst_fd: libc::c_int,
    end: u64,
    submitted: u64,
    written: u64,
    early_write: bool,
}

impl WritebackTracker {
    fn record(
        &mut self,
        delta: u64,
        start_early: bool,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        // A primeira leitura pode ativar a antecipação uma única vez.
        // Uma recusa do kernel a desativa pelo restante desta extensão.
        self.early_write |= start_early;
        on_written(delta)?;
        self.written += delta;
        if self.early_write
            && self.written - self.submitted >= WRITEBACK_STEP
            && self.written < self.end
        {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            self.early_write =
                start_writeback(self.dst_fd, self.submitted, self.written - self.submitted)?;
            self.submitted = self.written;
        }
        Ok(())
    }
}

/// Pede ao kernel que comece a gravar. Não substitui sync_data no fim do arquivo.
fn start_writeback(fd: libc::c_int, offset: u64, len: u64) -> io::Result<bool> {
    // SAFETY: o descritor permanece aberto durante toda a cópia. O intervalo já foi escrito.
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
