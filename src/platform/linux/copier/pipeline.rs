//! Um leitor adianta blocos enquanto o executor grava em ordem, ou faixas paralelas saturam
//! o barramento NVMe para arquivos gigantes sem reflink. A fila limitada freia a leitura quando
//! o destino demora e mantém a memória sob controle.
use crossbeam_channel::bounded;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::FALLBACK_BUF_SIZE;
use crate::core::operation_progress::CancelToken;
use crate::platform::files::{cancelled_error, truncated_error};
use crate::platform::linux::copy_affinity;

const BUFFERS: usize = 3;
const BTRFS_BLOCK: usize = 2 << 20;
const STRIPE_CHUNK: usize = 4 << 20;
pub(super) type Buffers = [Vec<u8>; BUFFERS];

pub(super) enum Layout {
    Standard,
    Btrfs {
        probe_disk: bool,
    },
    /// Fluxo local de alto desempenho (ex.: Btrfs → ext4 / ext4 → ext4) com 3 blocos de 2 MiB
    /// e preferência pelos núcleos de desempenho.
    FastStream {
        probe_disk: bool,
    },
}

/// Retorna `false` somente se o leitor não pôde iniciar. Nesse caso nenhum
/// byte foi gravado e o chamador ainda pode fazer a cópia sequencial.
pub(super) fn copy(
    src: &File,
    dst: &File,
    Range { start, end }: Range<u64>,
    layout: Layout,
    buffers: &mut Buffers,
    cancel: &CancelToken,
    report: &mut impl FnMut(u64, bool) -> io::Result<()>,
) -> io::Result<bool> {
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    // O leitor herda a máscara e a guarda restaura a do executor.
    let _affinity = if matches!(layout, Layout::Btrfs { .. } | Layout::FastStream { .. }) {
        copy_affinity::performance_cpus().and_then(|cpus| copy_affinity::prefer(&cpus, 2))
    } else {
        None
    };
    std::thread::scope(|scope| {
        let (recycle, free) = bounded(BUFFERS);
        let (ready, blocks) = bounded(BUFFERS);
        // Só as fatias circulam entre as threads. Mesmo se houver erro,
        // os buffers ficam com o executor para a próxima extensão.
        let (count, size, probe_disk) = match layout {
            Layout::Btrfs { probe_disk } => (2, BTRFS_BLOCK, probe_disk),
            Layout::FastStream { probe_disk } => (BUFFERS, BTRFS_BLOCK, probe_disk),
            Layout::Standard => (BUFFERS, FALLBACK_BUF_SIZE, false),
        };
        for buf in &mut buffers[..count] {
            buf.resize(size, 0);
            recycle.send(buf.as_mut_slice()).unwrap();
        }
        let read = move || -> io::Result<()> {
            let mut pos = start;
            while pos < end {
                let Ok(buf) = free.recv() else { break };
                if cancel.is_cancelled() {
                    return Err(cancelled_error());
                }
                let n = (end - pos).min(buf.len() as u64) as usize;
                src.read_exact_at(&mut buf[..n], pos)?;
                // O leitor é novo. Só antecipe a gravação no modo padrão se a
                // primeira leitura indicou acesso ao disco.
                let cold_start =
                    probe_disk && pos == start && crate::platform::fs_ops::thread_read_from_disk();
                if ready.send((pos, buf, n, cold_start)).is_err() {
                    break;
                }
                pos += n as u64;
            }
            Ok(())
        };
        let Ok(reader) = std::thread::Builder::new()
            .name("gt-copy-read".into())
            .spawn_scoped(scope, read)
        else {
            return Ok(false);
        };
        // Ao sair por erro, os canais fecham antes de o escopo aguardar o
        // leitor. A publicação e o progresso continuam no executor da cópia.
        for (offset, buf, n, cold_start) in blocks {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            dst.write_all_at(&buf[..n], offset)?;
            report(n as u64, cold_start)?;
            let _ = recycle.send(buf);
        }
        reader.join().expect("gt-copy-read")?;
        Ok(true)
    })
}

/// Copia um intervalo grande em faixas paralelas disjuntas (`pread` + `pwrite`), saturando a fila
/// de leitura do SSD NVMe (ex.: ext4 → Btrfs e ext4 → ext4) quando há vagas de banda livres.
/// `report` roda sempre na thread chamadora; memória limitada a `stripes × 4 MiB`.
/// Retorna `Ok(false)` apenas se nenhuma thread auxiliar pôde iniciar.
#[allow(clippy::too_many_arguments)]
pub(super) fn copy_striped(
    src: &File,
    dst: &File,
    Range { start, end }: Range<u64>,
    stripes: usize,
    early_write: bool,
    probe_disk: bool,
    cancel: &CancelToken,
    report: &mut impl FnMut(u64) -> io::Result<()>,
) -> io::Result<bool> {
    let total_len = end.saturating_sub(start);
    let total_chunks = total_len.div_ceil(STRIPE_CHUNK as u64) as usize;
    let stripes = stripes.clamp(2, 4).min(total_chunks);
    if stripes < 2 {
        return Ok(false);
    }
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    let _affinity =
        copy_affinity::performance_cpus().and_then(|cpus| copy_affinity::prefer(&cpus, stripes));

    let next_chunk = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let writeback = AtomicBool::new(early_write);
    let writeback_supported = AtomicBool::new(true);
    let dst_fd = dst.as_raw_fd();

    std::thread::scope(|scope| {
        let (tx, rx) = bounded::<io::Result<u64>>(stripes * 4);
        let mut spawned = 0usize;
        for idx in 0..stripes {
            let tx = tx.clone();
            let next_chunk = &next_chunk;
            let stop = &stop;
            let writeback = &writeback;
            let writeback_supported = &writeback_supported;
            let res = std::thread::Builder::new()
                .name(format!("gt-copy-stripe-{idx}"))
                .spawn_scoped(scope, move || {
                    let mut buf = vec![0u8; STRIPE_CHUNK];
                    let mut probed = false;
                    loop {
                        if stop.load(Ordering::Acquire) || cancel.is_cancelled() {
                            return;
                        }
                        let chunk_idx = next_chunk.fetch_add(1, Ordering::Relaxed);
                        if chunk_idx >= total_chunks {
                            return;
                        }
                        let offset = start + chunk_idx as u64 * STRIPE_CHUNK as u64;
                        let n = (end - offset).min(STRIPE_CHUNK as u64) as usize;
                        if let Err(err) = src.read_exact_at(&mut buf[..n], offset) {
                            let err = if err.kind() == io::ErrorKind::UnexpectedEof {
                                truncated_error()
                            } else {
                                err
                            };
                            stop.store(true, Ordering::Release);
                            let _ = tx.send(Err(err));
                            return;
                        }
                        if probe_disk && !probed && !writeback.load(Ordering::Relaxed) {
                            probed = true;
                            if crate::platform::fs_ops::thread_read_from_disk() {
                                writeback.store(true, Ordering::Relaxed);
                            }
                        }
                        if stop.load(Ordering::Acquire) || cancel.is_cancelled() {
                            return;
                        }
                        if let Err(err) = dst.write_all_at(&buf[..n], offset) {
                            stop.store(true, Ordering::Release);
                            let _ = tx.send(Err(err));
                            return;
                        }
                        if writeback.load(Ordering::Relaxed)
                            && writeback_supported.load(Ordering::Relaxed)
                            && offset + (n as u64) < end
                        {
                            // SAFETY: `dst_fd` permanece aberto durante todo o escopo e o trecho já foi gravado.
                            let rc = unsafe {
                                libc::sync_file_range(
                                    dst_fd,
                                    offset as _,
                                    n as _,
                                    libc::SYNC_FILE_RANGE_WRITE,
                                )
                            };
                            if rc != 0 {
                                let err = io::Error::last_os_error();
                                if matches!(
                                    err.raw_os_error(),
                                    Some(
                                        libc::ENOSYS
                                            | libc::EOPNOTSUPP
                                            | libc::EINVAL
                                            | libc::EPERM
                                            | libc::EINTR
                                    )
                                ) {
                                    writeback_supported.store(false, Ordering::Relaxed);
                                } else {
                                    stop.store(true, Ordering::Release);
                                    let _ = tx.send(Err(err));
                                    return;
                                }
                            }
                        }
                        if tx.send(Ok(n as u64)).is_err() {
                            return;
                        }
                    }
                });
            if res.is_ok() {
                spawned += 1;
            }
        }
        drop(tx);
        if spawned == 0 {
            return Ok(false);
        }
        let mut first_err: Option<io::Error> = None;
        for msg in rx {
            if cancel.is_cancelled() {
                stop.store(true, Ordering::Release);
                first_err.get_or_insert_with(cancelled_error);
                break;
            }
            match msg {
                Ok(n) => {
                    if let Err(err) = report(n) {
                        stop.store(true, Ordering::Release);
                        first_err.get_or_insert(err);
                        break;
                    }
                }
                Err(err) => {
                    stop.store(true, Ordering::Release);
                    first_err.get_or_insert(err);
                    break;
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_btrfs_uses_two_buffers_and_preserves_non_aligned_boundaries() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let mut buffers = Buffers::default();
        let start = 901;
        let size = BTRFS_BLOCK * 3 + 17;
        let end = start + size as u64;
        let mut data = vec![0u8; size];
        for (index, chunk) in data.chunks_mut(BTRFS_BLOCK).enumerate() {
            chunk.fill(index as u8 + 1);
        }
        src.write_all_at(&data, start).unwrap();
        dst.write_all_at(b"<", start - 1).unwrap();
        dst.write_all_at(b">", end).unwrap();
        let mut calls = Vec::new();
        assert!(
            copy(
                &src,
                &dst,
                start..end,
                Layout::Btrfs { probe_disk: false },
                &mut buffers,
                &CancelToken::new(),
                &mut |bytes, cold_start| {
                    assert!(!cold_start);
                    calls.push(bytes);
                    Ok(())
                },
            )
            .unwrap()
        );
        assert_eq!(
            buffers.each_ref().map(Vec::len),
            [BTRFS_BLOCK, BTRFS_BLOCK, 0]
        );
        let block = BTRFS_BLOCK as u64;
        assert_eq!(calls, [block, block, block, 17]);
        let mut actual = vec![0; size + 2];
        dst.read_exact_at(&mut actual, start - 1).unwrap();
        assert_eq!(actual[0], b'<');
        assert_eq!(&actual[1..size + 1], data);
        assert_eq!(actual[size + 1], b'>');
    }

    #[test]
    fn writes_only_the_requested_extent_including_its_short_tail() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let start = 901u64;
        let size = FALLBACK_BUF_SIZE + 31;
        let data = vec![0xa5; size];
        let end = start + size as u64;
        src.write_all_at(&data, start).unwrap();
        dst.write_all_at(b"<", start - 1).unwrap();
        dst.write_all_at(b">", end).unwrap();
        let mut calls = vec![];
        assert!(
            copy(
                &src,
                &dst,
                start..end,
                Layout::Standard,
                &mut Buffers::default(),
                &CancelToken::new(),
                &mut |n, _| {
                    calls.push(n);
                    Ok(())
                }
            )
            .unwrap()
        );
        assert_eq!(calls, [FALLBACK_BUF_SIZE as u64, 31]);
        let mut actual = vec![0; size + 2];
        dst.read_exact_at(&mut actual, start - 1).unwrap();
        assert_eq!(actual[0], b'<');
        assert_eq!(&actual[1..size + 1], data);
        assert_eq!(actual[size + 1], b'>');
    }

    #[test]
    fn buffers_survive_a_failed_extent_and_are_reused_without_stale_bytes() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let mut buffers = Buffers::default();
        let token = CancelToken::new();
        let size = FALLBACK_BUF_SIZE * BUFFERS + 37;
        src.write_all_at(&vec![0xff; size], 0).unwrap();
        copy(
            &src,
            &dst,
            0..size as u64,
            Layout::Standard,
            &mut buffers,
            &token,
            &mut |_, _| Err(io::ErrorKind::Interrupted.into()),
        )
        .unwrap_err();
        let pointers = buffers.each_ref().map(Vec::as_ptr);
        let data = vec![0x55; size];
        src.write_all_at(&data, 0).unwrap();
        assert!(
            copy(
                &src,
                &dst,
                0..size as u64,
                Layout::Standard,
                &mut buffers,
                &token,
                &mut |_, _| Ok(())
            )
            .unwrap()
        );
        assert_eq!(buffers.each_ref().map(Vec::as_ptr), pointers);
        let mut actual = vec![0; size];
        dst.read_exact_at(&mut actual, 0).unwrap();
        assert_eq!(actual, data);
    }

    #[test]
    fn cancellation_or_report_error_releases_a_reader_waiting_for_a_buffer() {
        let src = tempfile::tempfile().unwrap();
        let block = FALLBACK_BUF_SIZE as u64;
        let size = (BUFFERS + 3) as u64 * block;
        src.set_len(size).unwrap();
        for fail in [false, true] {
            let dst = tempfile::tempfile().unwrap();
            let token = CancelToken::new();
            let mut written = 0;
            let result = copy(
                &src,
                &dst,
                0..size,
                Layout::Standard,
                &mut Buffers::default(),
                &token,
                &mut |delta, _| {
                    written += delta;
                    if fail {
                        return Err(io::Error::from_raw_os_error(libc::ENOSPC));
                    }
                    token.cancel();
                    Ok(())
                },
            );
            let error = result.unwrap_err();
            if fail {
                assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
            } else {
                assert_eq!(error.kind(), io::ErrorKind::Interrupted);
            }
            assert_eq!(written, block);
            assert_eq!(dst.metadata().unwrap().len(), block);
        }
    }

    #[test]
    fn short_read_does_not_report_or_write_a_partial_block() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let block = FALLBACK_BUF_SIZE as u64;
        src.set_len(block + 10).unwrap();
        let mut written = 0;
        let err = copy(
            &src,
            &dst,
            0..2 * block,
            Layout::Standard,
            &mut Buffers::default(),
            &CancelToken::new(),
            &mut |n, _| {
                written += n;
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(written, block);
        assert_eq!(dst.metadata().unwrap().len(), block);
    }

    #[test]
    fn write_error_stops_the_reader_without_reporting_bytes() {
        let src = tempfile::tempfile().unwrap();
        let len = (BUFFERS + 2) as u64 * FALLBACK_BUF_SIZE as u64;
        src.set_len(len).unwrap();
        let input = tempfile::NamedTempFile::new().unwrap();
        let dst = File::open(input.path()).unwrap();
        let err = copy(
            &src,
            &dst,
            0..len,
            Layout::Standard,
            &mut Buffers::default(),
            &CancelToken::new(),
            &mut |_, _| panic!(),
        )
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EBADF));
    }

    #[test]
    fn striped_copy_preserves_non_aligned_extent_and_exact_byte_total() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let start = 777u64;
        let size = STRIPE_CHUNK * 3 + 12345;
        let end = start + size as u64;
        let mut data = vec![0u8; size];
        for (i, chunk) in data.chunks_mut(STRIPE_CHUNK).enumerate() {
            chunk.fill((i as u8).wrapping_mul(37).wrapping_add(11));
        }
        src.write_all_at(&data, start).unwrap();
        dst.write_all_at(b"<", start - 1).unwrap();
        dst.write_all_at(b">", end).unwrap();

        let mut reported = 0u64;
        let ran = copy_striped(
            &src,
            &dst,
            start..end,
            4,
            false,
            false,
            &CancelToken::new(),
            &mut |n| {
                reported += n;
                Ok(())
            },
        )
        .unwrap();
        assert!(ran);
        assert_eq!(reported, size as u64);
        let mut actual = vec![0u8; size + 2];
        dst.read_exact_at(&mut actual, start - 1).unwrap();
        assert_eq!(actual[0], b'<');
        assert_eq!(&actual[1..size + 1], data);
        assert_eq!(actual[size + 1], b'>');
    }

    #[test]
    fn striped_copy_handles_cancellation_truncation_and_write_errors() {
        let len = STRIPE_CHUNK as u64 * 4;
        let src = tempfile::tempfile().unwrap();
        src.set_len(len).unwrap();

        // Cancelamento interrompe imediatamente.
        let dst = tempfile::tempfile().unwrap();
        let token = CancelToken::new();
        let err = copy_striped(&src, &dst, 0..len, 2, false, false, &token, &mut |_| {
            token.cancel();
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);

        // Origem truncada devolve UnexpectedEof.
        let short_src = tempfile::tempfile().unwrap();
        short_src.set_len(STRIPE_CHUNK as u64 + 10).unwrap();
        let dst2 = tempfile::tempfile().unwrap();
        let err = copy_striped(
            &short_src,
            &dst2,
            0..len,
            2,
            false,
            false,
            &CancelToken::new(),
            &mut |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);

        // Destino somente leitura devolve EBADF.
        let ro_file = tempfile::NamedTempFile::new().unwrap();
        let ro_dst = File::open(ro_file.path()).unwrap();
        let err = copy_striped(
            &src,
            &ro_dst,
            0..len,
            2,
            false,
            false,
            &CancelToken::new(),
            &mut |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EBADF));
    }
}
