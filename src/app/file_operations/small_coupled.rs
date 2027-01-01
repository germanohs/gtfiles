//! Pipeline acoplado L1-hot para lotes de arquivos pequenos em ext4/XFS/F2FS/tmpfs.
//!
//! Cada executor lê e grava um bloco da mesma pasta, reutilizando os descritores e o
//! buffer. Se as leituras chegarem ao disco, uma fila compartilhada solicita ao kernel
//! os próximos blocos, inclusive quando cada pasta tem apenas um ou dois arquivos.
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::small_pipeline::{SmallChunk, SmallPipelineConfig, XattrList, write_preloaded_file};
use super::{OperationLog, PlannedFile};
use crate::core::operation_progress::CancelToken;
use crate::core::paths::normalize_lexical;
use crate::platform::copier::{
    NativeCopier, open_dir_no_symlinks, open_source_dir, open_source_prefetch,
    open_source_prefetch_at, read_user_xattrs,
};
use crate::platform::fs_ops::{hint_read_soon, thread_read_from_disk};
use crate::platform::linux::copy_affinity;

/// A primeira amostra vem depois de quatro arquivos, as seguintes a cada 64.
/// O contador pertence ao executor e sobrevive à mudança de pasta.
fn probe_due(processed: usize) -> bool {
    processed == 4 || (processed > 0 && processed.is_multiple_of(64))
}

/// Executa lotes de arquivos pequenos em destinos que escalam bem em metadados (ext4/XFS/F2FS/tmpfs).
/// Quando todos os blocos pequenos terminam, cada executor chama `on_worker_idle(&mut copier)`
/// para roubar trabalho restante das filas de arquivos médios/grandes.
pub(super) fn run_small_coupled<'a, F>(
    cfg: SmallPipelineConfig<'a>,
    log: &OperationLog,
    cancel: &CancelToken,
    on_worker_idle: F,
) where
    F: Fn(&mut NativeCopier) + Sync,
{
    if cfg.chunks.is_empty() || cancel.is_cancelled() {
        return;
    }
    let workers = cfg.write_workers.max(1).min(cfg.chunks.len());
    let preferred = cfg
        .prefer_pcores
        .then(copy_affinity::performance_cpus)
        .flatten();
    let next_chunk = AtomicUsize::new(0);
    // Fronteira de pré-aquecimento começa logo após os blocos iniciais atribuídos aos executores.
    let next_prefetch = AtomicUsize::new(workers);
    let cold_reads = AtomicBool::new(false);
    let lookahead_chunks = workers.clamp(4, 16);
    let chunks = cfg.chunks;
    let selected = cfg.selected;
    let topology = cfg.topology;
    let keep_source = cfg.keep_source;

    let run_worker = || {
        let mut copier = NativeCopier::new();
        copier.keep_source = keep_source;
        if let Some(topo) = topology {
            copier.apply_topology(topo);
        }
        coupled_worker_loop(
            chunks,
            &next_chunk,
            &next_prefetch,
            &cold_reads,
            lookahead_chunks,
            &mut copier,
            selected,
            log,
            cancel,
        );
        if !cancel.is_cancelled() {
            on_worker_idle(&mut copier);
        }
    };

    if workers == 1 {
        let _affinity = preferred
            .as_deref()
            .and_then(|cpus| copy_affinity::prefer(cpus, 1));
        run_worker();
        return;
    }

    std::thread::scope(|scope| {
        let mut spawned = 0usize;
        for idx in 0..workers {
            let preferred = preferred.as_deref();
            let run_worker = &run_worker;
            let res = std::thread::Builder::new()
                .name(format!("gt-copy-sm-{idx}"))
                .spawn_scoped(scope, move || {
                    let _affinity = preferred
                        .and_then(|cpus| copy_affinity::prefer(cpus, workers.min(cpus.len())));
                    run_worker();
                });
            if res.is_ok() {
                spawned += 1;
            }
        }
        if spawned == 0 {
            run_worker();
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn coupled_worker_loop<'a>(
    chunks: &'a [SmallChunk<'a>],
    next_chunk: &AtomicUsize,
    next_prefetch: &AtomicUsize,
    cold_reads: &AtomicBool,
    lookahead_chunks: usize,
    copier: &mut NativeCopier,
    selected: &'a [PlannedFile],
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let selected_range = selected.as_ptr_range();
    // Buffer único por thread: para arquivos de 4–32 KiB permanece 100% quente no cache L1.
    let mut buf = vec![0u8; super::copy_schedule::SMALL_TIER_MAX as usize];
    let mut xattr_unsupported = false;
    let mut processed = 0;

    loop {
        if cancel.is_cancelled() {
            break;
        }
        let idx = next_chunk.fetch_add(1, Ordering::Relaxed);
        let Some(chunk) = chunks.get(idx) else {
            break;
        };
        if chunk.files.is_empty() {
            continue;
        }

        let mut chunk_prefetched = cold_reads.load(Ordering::Relaxed);
        if chunk_prefetched {
            advance_prefetch_frontier(chunks, next_chunk, lookahead_chunks, next_prefetch, cancel);
        }

        // Arquivos novos usam um descritor de destino compartilhado por bloco.
        // Em uma pasta só de substituições o copiador já mantém seu próprio descritor.
        let has_new_files = chunk
            .files
            .iter()
            .any(|file| file.existing_target.is_none());
        let src_dir = chunk
            .files
            .first()
            .filter(|_| has_new_files)
            .and_then(|f| f.source.parent())
            .and_then(|p| open_source_dir(p).ok());
        let dst_parent = chunk
            .files
            .first()
            .and_then(|f| f.target.as_deref())
            .and_then(Path::parent);
        let mut shared_dst: Option<(&Path, fs::File)> = None;
        if has_new_files
            && copier.tmpfile_enabled()
            && let Some(parent) = dst_parent
        {
            if let Some(dir) = copier.take_dest_dir(parent) {
                shared_dst = Some((parent, dir));
            } else {
                copier.clear_dest_dir();
                if let Ok(Some(dir)) = open_dir_no_symlinks(&normalize_lexical(parent)) {
                    shared_dst = Some((parent, dir));
                }
            }
        }
        for (pos, &file) in chunk.files.iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            if !chunk_prefetched {
                let is_cold = if cold_reads.load(Ordering::Relaxed) {
                    true
                } else if probe_due(processed) && thread_read_from_disk() {
                    cold_reads.store(true, Ordering::Relaxed);
                    true
                } else {
                    false
                };
                if is_cold {
                    chunk_prefetched = true;
                    // Aquece de imediato o restante deste bloco (reusando `src_dir` aberto)
                    // e empurra a fronteira futura para eliminar paradas na troca de pasta.
                    prefetch_slice(&chunk.files[pos + 1..], src_dir.as_ref(), cancel);
                    advance_prefetch_frontier(
                        chunks,
                        next_chunk,
                        lookahead_chunks,
                        next_prefetch,
                        cancel,
                    );
                }
            }
            processed += 1;

            // Substituições aproveitam a mesma fila e leitura antecipada. A transferência
            // normal mantém o tratamento de esparsos e links e revalida o destino antes da troca.
            if file.existing_target.is_some() || file.snapshot.is_link() {
                let is_selected = selected_range.contains(&std::ptr::from_ref(file));
                super::copy::copy_and_count(file, is_selected, copier, log, cancel);
                continue;
            }
            let opened = match file.open_source_at_with_blocks(src_dir.as_ref()) {
                Ok((source, blocks)) if file.snapshot.may_be_sparse(blocks) => {
                    drop(source);
                    let selected = selected_range.contains(&std::ptr::from_ref(file));
                    super::copy::copy_and_count(file, selected, copier, log, cancel);
                    continue;
                }
                result => result.map(|(source, _)| source),
            };
            let dst_ref = shared_dst.as_ref().map(|(_, d)| d);
            copy_one_coupled(
                file,
                opened,
                &mut buf,
                &mut xattr_unsupported,
                dst_ref,
                copier,
                &selected_range,
                log,
                cancel,
            );
        }

        if let Some((parent, dir)) = shared_dst {
            copier.keep_dest_dir(parent, dir);
        }
    }
}

/// Avança a fronteira de `WILLNEED` para manter até `lookahead_chunks` blocos futuros aquecidos,
/// cada thread emitindo no máximo 2 blocos por rodada para não atrasar sua própria escrita.
fn advance_prefetch_frontier(
    chunks: &[SmallChunk<'_>],
    next_chunk: &AtomicUsize,
    lookahead_chunks: usize,
    next_prefetch: &AtomicUsize,
    cancel: &CancelToken,
) {
    for _ in 0..2 {
        if cancel.is_cancelled() {
            return;
        }
        let first = next_chunk.load(Ordering::Relaxed);
        let target = (first + lookahead_chunks).min(chunks.len());
        let Some(p) = reserve_prefetch(next_prefetch, first, target) else {
            return;
        };
        let ahead = &chunks[p];
        let ahead_dir = ahead
            .files
            .first()
            .and_then(|f| f.source.parent())
            .and_then(|path| open_source_dir(path).ok());
        prefetch_slice(&ahead.files, ahead_dir.as_ref(), cancel);
    }
}

/// Se a leitura sair do cache no meio da cópia, pule os blocos que já foram
/// distribuídos. A reserva e o limite da janela são verificados juntos.
fn reserve_prefetch(next: &AtomicUsize, first: usize, end: usize) -> Option<usize> {
    next.try_update(Ordering::Relaxed, Ordering::Relaxed, |cursor| {
        let index = cursor.max(first);
        (index < end).then(|| index + 1)
    })
    .ok()
    .map(|old| old.max(first))
}

fn prefetch_slice(files: &[&PlannedFile], src_dir: Option<&fs::File>, cancel: &CancelToken) {
    use std::os::unix::fs::MetadataExt;
    for &file in files {
        if cancel.is_cancelled() {
            return;
        }
        if file.snapshot.len == 0 {
            continue;
        }
        let Ok(fd) = (match (src_dir, file.source.file_name()) {
            (Some(dir), Some(name)) => open_source_prefetch_at(dir, name),
            _ => open_source_prefetch(&file.source),
        }) else {
            continue;
        };
        if let Ok(meta) = fd.metadata()
            && meta.is_file()
            && (meta.dev(), meta.ino()) == (file.snapshot.dev, file.snapshot.ino)
        {
            hint_read_soon(&fd, file.snapshot.len);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn copy_one_coupled(
    file: &PlannedFile,
    opened: io::Result<fs::File>,
    buf: &mut [u8],
    xattr_unsupported: &mut bool,
    shared_dir: Option<&fs::File>,
    copier: &mut NativeCopier,
    selected_range: &std::ops::Range<*const PlannedFile>,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let metrics = &log.metrics;
    metrics.current_path(&file.source);
    let len = file.snapshot.len as usize;
    let read_res: io::Result<XattrList> = (|| {
        let src_file = opened?;
        if len > 0 {
            src_file.read_exact_at(&mut buf[..len], 0).map_err(|err| {
                if err.kind() == io::ErrorKind::UnexpectedEof {
                    io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        t!(
                            "O arquivo foi truncado durante a cópia.",
                            "The file was truncated during the copy."
                        ),
                    )
                } else {
                    err
                }
            })?;
        }
        let xattrs = if *xattr_unsupported {
            Vec::new()
        } else {
            read_user_xattrs(src_file.as_raw_fd(), xattr_unsupported)
        };
        file.finish_read(src_file, cancel)?;
        Ok(xattrs)
    })();
    let xattrs = match read_res {
        Ok(x) => x,
        Err(err) => {
            if !cancel.is_cancelled() {
                log.record_error(&file.source, &err);
            }
            return;
        }
    };
    let mut written: u64 = 0;
    let res = write_preloaded_file(
        file,
        &buf[..len],
        &xattrs,
        shared_dir,
        copier,
        cancel,
        &mut |delta| {
            written += delta;
            metrics.written(delta);
        },
    );
    match res {
        Ok(()) => {
            if selected_range.contains(&std::ptr::from_ref(file)) {
                log.created.commit(&file.source);
            }
            metrics.complete_file(file.snapshot.len, false);
        }
        Err(err) => {
            if written > 0 {
                metrics.abandon(written);
            }
            if !cancel.is_cancelled() {
                log.record_error(&file.source, &err);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_for_disk_reads_even_when_the_first_folders_are_tiny_or_cached() {
        let probes: Vec<_> = (0..130).filter(|&n| probe_due(n)).collect();
        assert_eq!(probes, [4, 64, 128]);
    }

    #[test]
    fn late_prefetch_starts_at_pending_work_and_stays_inside_the_window() {
        let cursor = AtomicUsize::new(8);
        assert_eq!(reserve_prefetch(&cursor, 200, 202), Some(200));
        assert_eq!(reserve_prefetch(&cursor, 200, 202), Some(201));
        assert_eq!(reserve_prefetch(&cursor, 200, 202), None);
        assert_eq!(reserve_prefetch(&cursor, 201, 203), Some(202));
        assert_eq!(reserve_prefetch(&cursor, 240, 240), None);
    }
}
