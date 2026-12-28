//! Pipeline desacoplado de leitores e escritores para lotes de arquivos pequenos em SSD/NVMe.
//!
//! Separa a profundidade de fila de leitura (alta em NVMe, usando `openat` por pasta e ordem de
//! inode) da concorrência de criação no destino (reduzida no Btrfs para evitar disputa na árvore
//! de metadados, mais ampla em ext4/XFS/F2FS). Um pool limitado de slabs reutilizáveis mantém
//! o uso de memória estritamente limitado (tipicamente 6–24 MiB) e garante a mesma validação de
//! integridade (`O_NOFOLLOW`, `flock`, dupla conferência `fstat` e publicação atômica por
//! `O_TMPFILE` + `linkat`) do caminho tradicional.
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use uuid::Uuid;

use crossbeam_channel::bounded;

use super::{OperationLog, PlannedFile};
use crate::core::operation_progress::CancelToken;
use crate::core::paths::normalize_lexical;
use crate::platform::copier::{
    NativeCopier, cancelled_error, open_dir_no_symlinks, open_source_dir, publish_tmpfile,
    read_user_xattrs, rename_noreplace,
};
use crate::platform::fs_ops::{is_link_or_reparse, set_owner_rw_permissions};
use crate::platform::linux::copy_affinity;
use crate::platform::linux::storage_topology::CopyTopology;

/// Capacidade fixa de cada slab (256 KiB cabe no cache L2 dos P-cores e evita realocações/memset).
pub(super) const SLAB_CAPACITY: usize = 256 << 10;

/// Um bloco coerente de arquivos pequenos da mesma pasta de origem e mesma pasta de destino,
/// já ordenados por `ino` na origem e limitados em quantidade e carga útil.
pub(super) struct SmallChunk<'a> {
    pub(super) files: Vec<&'a PlannedFile>,
    pub(super) payload_bytes: usize,
}

pub(super) type XattrList = Vec<(CString, Vec<u8>)>;

struct ReadyItem<'a> {
    file: &'a PlannedFile,
    offset: usize,
    len: usize,
    xattrs: XattrList,
}

struct Slab<'a> {
    data: Vec<u8>,
    used: usize,
    dst_parent: Option<&'a Path>,
    items: Vec<ReadyItem<'a>>,
}

impl Slab<'_> {
    fn new() -> Self {
        Self {
            data: vec![0u8; SLAB_CAPACITY],
            used: 0,
            dst_parent: None,
            items: Vec::with_capacity(64),
        }
    }

    fn clear(&mut self) {
        self.used = 0;
        self.dst_parent = None;
        self.items.clear();
    }
}

pub(super) struct SmallPipelineConfig<'a> {
    pub(super) chunks: &'a [SmallChunk<'a>],
    pub(super) read_workers: usize,
    pub(super) write_workers: usize,
    pub(super) selected: &'a [PlannedFile],
    pub(super) prefer_pcores: bool,
    pub(super) topology: Option<CopyTopology>,
    pub(super) keep_source: bool,
}

/// Executa o pipeline desacoplado de arquivos pequenos. Quando todos os lotes pequenos terminam,
/// cada thread escritora chama `on_writer_idle(&mut copier)` para roubar trabalho restante das
/// filas de arquivos médios/grandes sem deixar núcleos ociosos.
pub(super) fn run_small_pipeline<'a, F>(
    cfg: SmallPipelineConfig<'a>,
    log: &OperationLog,
    cancel: &CancelToken,
    on_writer_idle: F,
) where
    F: Fn(&mut NativeCopier) + Sync,
{
    if cfg.chunks.is_empty() || cancel.is_cancelled() {
        return;
    }
    let write_workers = cfg.write_workers.max(1).min(cfg.chunks.len());
    let read_workers = cfg.read_workers.max(1).min(cfg.chunks.len());
    let slab_count = (write_workers * 2).max(read_workers).clamp(4, 20);

    let preferred = cfg
        .prefer_pcores
        .then(copy_affinity::performance_cpus)
        .flatten();
    let selected = cfg.selected;
    let next_chunk = AtomicUsize::new(0);

    let (free_tx, free_rx) = bounded::<Slab<'a>>(slab_count);
    let (ready_tx, ready_rx) = bounded::<Slab<'a>>(slab_count);
    for _ in 0..slab_count {
        let _ = free_tx.send(Slab::new());
    }

    std::thread::scope(|scope| {
        for idx in 0..read_workers {
            let free_rx = free_rx.clone();
            let ready_tx = ready_tx.clone();
            let next_chunk = &next_chunk;
            let chunks = cfg.chunks;
            let preferred = preferred.as_deref();
            let _ = std::thread::Builder::new()
                .name(format!("gt-copy-sread-{idx}"))
                .spawn_scoped(scope, move || {
                    // Limita o requisito ao número de P-cores disponíveis para não desativar
                    // silenciosamente a afinidade quando `read + write > pcores`.
                    let _affinity = preferred
                        .and_then(|cpus| copy_affinity::prefer(cpus, read_workers.min(cpus.len())));
                    reader_loop(chunks, next_chunk, free_rx, ready_tx, log, cancel);
                });
        }
        // Só as threads leitoras mantêm `ready_tx`: ao terminarem, `ready_rx` fecha automaticamente.
        drop(ready_tx);
        drop(free_rx);

        let mut spawned_writers = 0usize;
        for idx in 0..write_workers {
            let ready_rx = ready_rx.clone();
            let free_tx = free_tx.clone();
            let preferred = preferred.as_deref();
            let on_writer_idle = &on_writer_idle;
            let topology = cfg.topology;
            let keep_source = cfg.keep_source;
            let res = std::thread::Builder::new()
                .name(format!("gt-copy-swrite-{idx}"))
                .spawn_scoped(scope, move || {
                    // Os escritores (criação de metadados no Btrfs/ext4) têm prioridade nos P-cores.
                    let _affinity = preferred.and_then(|cpus| {
                        copy_affinity::prefer(cpus, write_workers.min(cpus.len()))
                    });
                    let mut copier = NativeCopier::new();
                    copier.keep_source = keep_source;
                    if let Some(topo) = topology {
                        copier.apply_topology(topo);
                    }
                    writer_loop(&mut copier, ready_rx, free_tx, selected, log, cancel);
                    if !cancel.is_cancelled() {
                        on_writer_idle(&mut copier);
                    }
                });
            if res.is_ok() {
                spawned_writers += 1;
            }
        }
        if spawned_writers == 0 {
            let mut copier = NativeCopier::new();
            copier.keep_source = cfg.keep_source;
            if let Some(topo) = cfg.topology {
                copier.apply_topology(topo);
            }
            writer_loop(&mut copier, ready_rx, free_tx, selected, log, cancel);
            if !cancel.is_cancelled() {
                on_writer_idle(&mut copier);
            }
        } else {
            // Só as threads escritoras mantêm `free_tx`: ao saírem por cancelamento, leitores acordam.
            drop(free_tx);
            drop(ready_rx);
        }
    });
}

fn reader_loop<'a>(
    chunks: &'a [SmallChunk<'a>],
    next_chunk: &AtomicUsize,
    free_rx: crossbeam_channel::Receiver<Slab<'a>>,
    ready_tx: crossbeam_channel::Sender<Slab<'a>>,
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let mut spare_slab: Option<Slab<'a>> = None;
    let mut xattr_unsupported = false;
    loop {
        if cancel.is_cancelled() {
            return;
        }
        let idx = next_chunk.fetch_add(1, Ordering::Relaxed);
        if idx >= chunks.len() {
            return;
        }
        let chunk = &chunks[idx];
        let mut slab = match spare_slab.take() {
            Some(s) => s,
            None => match free_rx.recv() {
                Ok(s) => s,
                Err(_) => return,
            },
        };
        slab.clear();
        if slab.data.len() < chunk.payload_bytes {
            slab.data.resize(chunk.payload_bytes, 0);
        }
        slab.dst_parent = chunk
            .files
            .first()
            .and_then(|f| f.target.as_deref())
            .and_then(Path::parent);

        let src_dir = chunk
            .files
            .first()
            .and_then(|f| f.source.parent())
            .and_then(|p| open_source_dir(p).ok());

        for &file in &chunk.files {
            if cancel.is_cancelled() {
                return;
            }
            match read_small_file(
                file,
                src_dir.as_ref(),
                &mut slab.data,
                &mut slab.used,
                &mut xattr_unsupported,
                cancel,
            ) {
                Ok(loaded) => {
                    slab.items.push(ReadyItem {
                        file,
                        offset: loaded.offset,
                        len: loaded.len,
                        xattrs: loaded.xattrs,
                    });
                }
                Err(err) => {
                    if !cancel.is_cancelled() {
                        log.record_error(&file.source, &err);
                    }
                }
            }
        }

        if slab.items.is_empty() {
            // Nenhum item válido neste bloco: reaproveite o slab localmente no próximo bloco.
            spare_slab = Some(slab);
            continue;
        }
        if ready_tx.send(slab).is_err() {
            return;
        }
    }
}

struct LoadedSmallFile {
    offset: usize,
    len: usize,
    xattrs: XattrList,
}

fn read_small_file(
    file: &PlannedFile,
    src_dir: Option<&fs::File>,
    buf: &mut Vec<u8>,
    used: &mut usize,
    xattr_unsupported: &mut bool,
    cancel: &CancelToken,
) -> io::Result<LoadedSmallFile> {
    let (src_file, _blocks) = file.open_source_at_with_blocks(src_dir)?;
    let len = file.snapshot.len as usize;
    let offset = *used;
    if len > 0 {
        let end = offset + len;
        if buf.len() < end {
            buf.resize(end, 0);
        }
        if let Err(err) = src_file.read_exact_at(&mut buf[offset..end], 0) {
            let mapped = if err.kind() == io::ErrorKind::UnexpectedEof {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    t!(
                        "O arquivo foi truncado durante a cópia.",
                        "The file was truncated during the copy."
                    ),
                )
            } else {
                err
            };
            return Err(mapped);
        }
    }
    let xattrs = if *xattr_unsupported {
        Vec::new()
    } else {
        read_user_xattrs(src_file.as_raw_fd(), xattr_unsupported)
    };
    file.finish_read(src_file, cancel)?;
    *used = offset + len;
    Ok(LoadedSmallFile {
        offset,
        len,
        xattrs,
    })
}

fn writer_loop<'a>(
    copier: &mut NativeCopier,
    ready_rx: crossbeam_channel::Receiver<Slab<'a>>,
    free_tx: crossbeam_channel::Sender<Slab<'a>>,
    selected: &'a [PlannedFile],
    log: &OperationLog,
    cancel: &CancelToken,
) {
    let selected_range = selected.as_ptr_range();
    while let Ok(mut slab) = ready_rx.recv() {
        if cancel.is_cancelled() {
            return;
        }
        // Todos os arquivos do slab compartilham a mesma pasta de destino: retire o descritor
        // uma única vez por lote (em vez de retirar/devolver a cada arquivo).
        let mut shared_dir: Option<(&Path, fs::File)> = None;
        if copier.tmpfile_enabled()
            && let Some(parent) = slab.dst_parent
        {
            if let Some(dir) = copier.take_dest_dir(parent) {
                shared_dir = Some((parent, dir));
            } else {
                copier.clear_dest_dir();
                if let Ok(Some(dir)) = open_dir_no_symlinks(&normalize_lexical(parent)) {
                    shared_dir = Some((parent, dir));
                }
            }
        }

        for item in &slab.items {
            if cancel.is_cancelled() {
                if let Some((parent, dir)) = shared_dir.take() {
                    copier.keep_dest_dir(parent, dir);
                }
                return;
            }
            let file = item.file;
            let data = &slab.data[item.offset..item.offset + item.len];
            let metrics = &log.metrics;
            metrics.current_path(&file.source);
            let mut written: u64 = 0;
            let dir_ref = shared_dir.as_ref().map(|(_, d)| d);
            let result = write_preloaded_file(
                file,
                data,
                &item.xattrs,
                dir_ref,
                copier,
                cancel,
                &mut |delta| {
                    written += delta;
                    metrics.written(delta);
                },
            );
            match result {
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
        if let Some((parent, dir)) = shared_dir {
            copier.keep_dest_dir(parent, dir);
        }
        slab.clear();
        // Quando todos os leitores já encerraram, `free_rx` fecha; descarte o slab e siga
        // drenando os blocos restantes ainda presentes em `ready_rx`.
        let _ = free_tx.send(slab);
    }
}

pub(super) fn write_preloaded_file(
    file: &PlannedFile,
    data: &[u8],
    xattrs: &[(CString, Vec<u8>)],
    shared_dir: Option<&fs::File>,
    copier: &mut NativeCopier,
    cancel: &CancelToken,
    on_written: &mut impl FnMut(u64),
) -> io::Result<()> {
    let target = file.target.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Destino ausente para cópia.",
                "Missing destination for the copy."
            ),
        )
    })?;
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Pasta de destino inválida.", "Invalid destination folder."),
        )
    })?;
    if cancel.is_cancelled() {
        return Err(cancelled_error());
    }
    if copier.tmpfile_enabled()
        && let Some(name) = target.file_name()
    {
        let name_taken = |err: io::Error| {
            if err.kind() != io::ErrorKind::AlreadyExists {
                return err;
            }
            file.check_copy_paths(target).err().unwrap_or(err)
        };
        if let Some(dir) = shared_dir {
            match copier.write_preloaded_to_tmpfile(data, xattrs, &file.snapshot, dir, cancel) {
                Ok(Some(unnamed)) => {
                    if !data.is_empty() {
                        on_written(data.len() as u64);
                    }
                    return publish_tmpfile(&unnamed, dir, name).map_err(name_taken);
                }
                Ok(None) => {}
                Err(err) => return Err(name_taken(err)),
            }
        } else {
            let opened = match open_dir_no_symlinks(&normalize_lexical(parent)) {
                Ok(dir) => dir,
                Err(err) => {
                    return Err(super::validate::validate_destination_path(target, false)
                        .err()
                        .unwrap_or(err));
                }
            };
            if let Some(dir) = opened {
                match copier.write_preloaded_to_tmpfile(data, xattrs, &file.snapshot, &dir, cancel)
                {
                    Ok(Some(unnamed)) => {
                        if !data.is_empty() {
                            on_written(data.len() as u64);
                        }
                        return publish_tmpfile(&unnamed, &dir, name).map_err(name_taken);
                    }
                    Ok(None) => {}
                    Err(err) => return Err(name_taken(err)),
                }
            }
        }
    }

    // Fallback clássico (sistemas de arquivos sem O_TMPFILE ou sem openat2).
    file.check_copy_paths(target)?;
    let temp = parent.join(format!(".gt-{}.tmp", Uuid::new_v4().simple()));
    let result: io::Result<()> = (|| {
        copier.write_preloaded_to_new_file(data, xattrs, &file.snapshot, &temp, cancel)?;
        if !data.is_empty() {
            on_written(data.len() as u64);
        }
        file.validate_target(target)?;
        rename_noreplace(&temp, target)
    })();
    if result.is_err()
        && let Ok(meta) = fs::symlink_metadata(&temp)
        && !is_link_or_reparse(&meta)
    {
        set_owner_rw_permissions(&temp);
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Agrupa arquivos pequenos por `(pasta_origem, pasta_destino)`, ordena cada pasta por `ino`
/// crescente na origem, divide pastas grandes em pedaços limitados (até `max_files` e
/// `max_payload_bytes`) e intercala pelo índice do pedaço (pedaço 0 de todas as pastas antes do
/// pedaço 1) para eliminar disputa de trava entre threads e maximizar localidade.
pub(super) fn build_small_chunks<'a>(
    files: Vec<&'a PlannedFile>,
    max_files: usize,
    max_payload_bytes: usize,
) -> Vec<SmallChunk<'a>> {
    use std::collections::HashMap;
    if files.is_empty() {
        return Vec::new();
    }
    let max_files = max_files.max(1);
    let max_payload_bytes = max_payload_bytes.max(4096);

    let mut group_idx: HashMap<(Option<&Path>, Option<&Path>), usize> = HashMap::new();
    let mut groups: Vec<Vec<&'a PlannedFile>> = Vec::new();
    // Caminho rápido: o inventário já entrega arquivos da mesma pasta consecutivos na maioria dos casos.
    let mut last_key: Option<(Option<&Path>, Option<&Path>)> = None;
    let mut last_slot: usize = 0;
    for file in files {
        let key = (
            file.source.parent(),
            file.target.as_deref().and_then(Path::parent),
        );
        let slot = if last_key == Some(key) {
            last_slot
        } else {
            let s = *group_idx.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            last_key = Some(key);
            last_slot = s;
            s
        };
        groups[slot].push(file);
    }

    let mut tagged: Vec<(usize, SmallChunk<'a>)> = Vec::new();
    for mut group in groups {
        // Ordem de inode na origem melhora localidade na tabela de inodes (ext4) e folhas B-tree (Btrfs).
        group.sort_unstable_by_key(|f| f.snapshot.ino);
        let mut part = 0usize;
        let mut current = Vec::new();
        let mut current_bytes = 0usize;
        for file in group {
            let len = file.snapshot.len as usize;
            if !current.is_empty()
                && (current.len() >= max_files || current_bytes + len > max_payload_bytes)
            {
                tagged.push((
                    part,
                    SmallChunk {
                        files: std::mem::take(&mut current),
                        payload_bytes: current_bytes,
                    },
                ));
                current_bytes = 0;
                part += 1;
            }
            current.push(file);
            current_bytes += len;
        }
        if !current.is_empty() {
            tagged.push((
                part,
                SmallChunk {
                    files: current,
                    payload_bytes: current_bytes,
                },
            ));
        }
    }

    // Estável: pedaço 0 de todas as pastas primeiro, depois pedaço 1, etc.
    tagged.sort_by_key(|(part, _)| *part);
    tagged.into_iter().map(|(_, chunk)| chunk).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};

    fn fake(src: &str, dst: &str, ino: u64, len: u64) -> PlannedFile {
        PlannedFile {
            source: src.into(),
            target: Some(dst.into()),
            snapshot: FileSnapshot {
                dev: 1,
                ino,
                len,
                mtime_sec: 0,
                mtime_nsec: 0,
                atime_sec: 0,
                atime_nsec: 0,
                mode: 0o644,
                read_only: false,
            },
            conflict_mode: CopyConflictMode::Rename,
            existing_target: None,
        }
    }

    #[test]
    fn small_chunks_group_by_folder_sort_by_inode_and_round_robin_parts() {
        let files = [
            fake("a/3", "out/a/3", 30, 1024),
            fake("a/1", "out/a/1", 10, 1024),
            fake("a/4", "out/a/4", 40, 1024),
            fake("a/2", "out/a/2", 20, 1024),
            fake("b/2", "out/b/2", 200, 1024),
            fake("b/1", "out/b/1", 100, 1024),
        ];
        let chunks = build_small_chunks(files.iter().collect(), 2, 512 << 10);
        assert_eq!(chunks.len(), 3);
        // Pedaço 0 de `a` (inodes 10, 20), pedaço 0 de `b` (inodes 100, 200), pedaço 1 de `a` (30, 40).
        let inos: Vec<Vec<u64>> = chunks
            .iter()
            .map(|c| c.files.iter().map(|f| f.snapshot.ino).collect())
            .collect();
        assert_eq!(inos, vec![vec![10, 20], vec![100, 200], vec![30, 40]]);
    }

    #[test]
    fn small_chunks_respect_payload_byte_budget() {
        let files = [
            fake("a/1", "out/a/1", 1, 64 << 10),
            fake("a/2", "out/a/2", 2, 64 << 10),
            fake("a/3", "out/a/3", 3, 64 << 10),
        ];
        let chunks = build_small_chunks(files.iter().collect(), 64, 128 << 10);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].files.len(), 2);
        assert_eq!(chunks[0].payload_bytes, 128 << 10);
        assert_eq!(chunks[1].files.len(), 1);
    }
}
