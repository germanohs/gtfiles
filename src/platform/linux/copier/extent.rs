//! Transferência dos dados: `copy_file_range`, `sendfile`, leitura adiantada ou buffer comum,
//! conforme o que o kernel aceita entre as duas pontas.
use std::fs::File;
use std::io::{self, Seek, SeekFrom};
use std::ops::Range;
use std::os::fd::AsRawFd;

use super::{
    BTRFS_BATCH_MIN, BtrfsBatch, CHUNK_SIZE, FALLBACK_BUF_SIZE, LARGE_FILE_THRESHOLD,
    LARGE_TRANSFER, LinuxNativeCopier, PIPELINE_MIN, SEQUENTIAL_MIN, WRITEBACK_STEP, pipeline,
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
        if (self.parallel_ranges || pair)
            && across_local_fs
            && remaining >= PIPELINE_MIN
            && fs_ops::is_btrfs_file(dst)
        {
            return Some(pipeline::Layout::Btrfs {
                probe_disk: !continuous && (pair || remaining >= LARGE_FILE_THRESHOLD),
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
    pub(super) fn copy_extent(
        &mut self,
        src: &mut File,
        dst: &mut File,
        range: Range<u64>,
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
        let mut report = |delta, start_early| {
            // A primeira leitura pode ativar a antecipação uma única vez.
            // Uma recusa do kernel a desativa pelo restante desta extensão.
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
        let mut use_sendfile = false;
        let mut input_before = None;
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
                report(n as u64, cold_start)?;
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
            // EXDEV é a recusa do kernel. Comparar st_dev aqui também afetaria
            // subvolumes Btrfs que aceitam a cópia nativa.
            let across_local_fs = !use_sendfile
                && err.raw_os_error() == Some(libc::EXDEV)
                && remaining >= SEQUENTIAL_MIN
                && (continuous || (fs_ops::is_local_disk(src) && fs_ops::is_local_disk(dst)));
            if !use_sendfile
                && let Some(layout) = self.read_layout(dst, remaining, across_local_fs, continuous)
                && pipeline::copy(
                    src,
                    dst,
                    pos..range.end,
                    layout,
                    &mut self.buffers,
                    cancel,
                    &mut report,
                )?
            {
                return Ok(());
            }
            // Tanto sendfile quanto o caminho por buffer devem retomar no
            // primeiro byte pendente, inclusive após uma transferência parcial.
            src.seek(SeekFrom::Start(pos))?;
            dst.seek(SeekFrom::Start(pos))?;
            if across_local_fs {
                if !continuous
                    && self.batch == BtrfsBatch::Sendfile
                    && remaining >= BTRFS_BATCH_MIN
                    && fs_ops::is_btrfs_file(dst)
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
                &mut |delta| report(delta, false),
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

    pub(super) fn copy_sparse<F>(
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
