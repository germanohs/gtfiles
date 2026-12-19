//! A ordem de execução é separada do inventário usado para validar e mover os arquivos.
use super::PlannedFile;
use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::path::Path;

// Trabalho aproximado para abrir, criar e finalizar um arquivo, inclusive se vazio.
const PER_FILE: u64 = 32 << 10;

pub(super) struct CopySchedule<'a> {
    pub files: Vec<&'a PlannedFile>,
    pub workers: usize,
    local_btrfs: bool,
    #[cfg(target_os = "linux")]
    pub prefer_performance: bool,
}

impl<'a> CopySchedule<'a> {
    pub fn new(files: &'a [PlannedFile], budget: usize, btrfs_dev: Option<u64>) -> Self {
        let local_btrfs = btrfs_dev.is_some_and(|dev| files.iter().all(|f| f.snapshot.dev == dev));
        // No Btrfs a criação de metadados é o gargalo, sobretudo com reflink local.
        let workers = match btrfs_dev {
            Some(_) if local_btrfs => budget.min(4),
            Some(_) => budget.min(8),
            None => budget,
        };
        let mut queue = Self {
            files: files.iter().collect(),
            workers: workers.max(1).min(files.len()),
            local_btrfs,
            #[cfg(target_os = "linux")]
            prefer_performance: local_btrfs && files.len() >= 4096,
        };
        if queue.workers <= 1 {
            return queue;
        }

        let one_folder = !queue.local_btrfs && {
            let first = parent(&files[0]);
            files.iter().all(|f| parent(f) == first)
        };
        // Em uma seleção mista, priorize os dados que precisam cruzar volumes.
        // Se todos são locais, o tamanho ainda importa quando o Btrfs recusa
        // a clonagem (por exemplo, um destino com chattr +C).
        let transfer = |file: &PlannedFile| {
            if !queue.local_btrfs && btrfs_dev == Some(file.snapshot.dev) {
                0
            } else {
                file.snapshot.len
            }
        };
        let (bytes, largest) = files
            .iter()
            .map(&transfer)
            .fold((0u128, 0), |(total, max), len| {
                (total + u128::from(len), max.max(len))
            });
        #[cfg(target_os = "linux")]
        if !queue.local_btrfs {
            let cpus = crate::core::parallel::available_threads();
            let limit = local_workers(files, queue.workers, one_folder, cpus);
            // Evita consultar a topologia para cópias curtas. Os bytes vêm do
            // inventário, sem reabrir arquivos para calcular o limiar.
            let large_transfer = bytes >= 32 << 20;
            if (limit < queue.workers || large_transfer) && is_local_copy(files) {
                queue.prefer_performance = large_transfer && limit > 1;
                queue.workers = limit;
                if limit == 1 {
                    return queue;
                }
            }
        }
        let cutoff = priority_cutoff(bytes, files.len(), queue.workers);
        if btrfs_dev.is_none() && !one_folder {
            interleave_by_parent(&mut queue.files);
        }
        if largest >= cutoff {
            // Estável: mantém a intercalação entre os pequenos e nos empates.
            queue.files.sort_by_key(|file| {
                let size = transfer(file);
                Reverse(if size >= cutoff { size } else { 0 })
            });
        }
        queue
    }
}

/// Uma pasta concentra as criações sob a mesma trava. Em várias pastas, outra
/// thread pode aproveitar o tempo de espera pela E/S de cada CPU.
#[cfg(target_os = "linux")]
fn local_workers(files: &[PlannedFile], budget: usize, one_folder: bool, cpus: usize) -> usize {
    let limit = budget.min(if one_folder { cpus.min(8) } else { cpus * 2 });
    // Uma transferência grande ocupa um só executor. Agrupar o peso das
    // pequenas evita criar uma thread por arquivo nos lotes curtos.
    const PER_WORKER: u64 = 1 << 20;
    if files.len() >= limit * (PER_WORKER / PER_FILE) as usize {
        return limit;
    }
    let work: u64 = files
        .iter()
        .map(|f| f.snapshot.len.saturating_add(PER_FILE).min(PER_WORKER))
        .sum();
    (work.div_ceil(PER_WORKER) as usize).min(limit)
}

/// Em rede, a latência pode dominar mesmo em arquivos vazios. Só reduzimos
/// a fila para sistemas locais conhecidos e origens em um único volume.
#[cfg(target_os = "linux")]
fn is_local_copy(files: &[PlannedFile]) -> bool {
    use crate::platform::fs_ops::is_local_fs;
    let first = &files[0];
    files.iter().all(|f| f.snapshot.dev == first.snapshot.dev)
        && first
            .target
            .as_deref()
            .and_then(|p| p.parent())
            .is_some_and(is_local_fs)
        && is_local_fs(&first.source)
}

/// Antecipa quem ocupa pelo menos 1/8 da carga média de um executor. Evita ordenar
/// miudezas e conserva a prioridade anterior para arquivos a partir de 16 MiB.
fn priority_cutoff(bytes: u128, count: usize, workers: usize) -> u64 {
    let work = bytes + count as u128 * u128::from(PER_FILE);
    work.div_ceil(workers as u128 * 8).clamp(1 << 20, 16 << 20) as u64
}

fn parent(file: &PlannedFile) -> Option<&Path> {
    file.target.as_deref().unwrap_or(&file.source).parent()
}

/// Alterna pastas para reduzir a disputa pela trava do diretório. Somente as
/// referências mudam de lugar, sem clonar os caminhos nem mover os registros.
fn interleave_by_parent(files: &mut [&PlannedFile]) {
    let mut slots = HashMap::new();
    let mut groups = Vec::new();
    for file in files.iter().copied() {
        let slot = slots.entry(parent(file)).or_insert_with(|| {
            groups.push(VecDeque::new());
            groups.len() - 1
        });
        groups[*slot].push_back(file);
    }
    let mut out = files.iter_mut();
    while !groups.is_empty() {
        groups.retain_mut(|group| {
            *out.next().unwrap() = group.pop_front().unwrap();
            !group.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};

    fn file(path: &str, dev: u64, len: u64) -> PlannedFile {
        PlannedFile {
            source: path.into(),
            target: None,
            snapshot: FileSnapshot {
                dev,
                ino: 0,
                len,
                mtime_sec: 0,
                mtime_nsec: 0,
                atime_sec: 0,
                atime_nsec: 0,
                mode: 0,
                read_only: false,
            },
            conflict_mode: CopyConflictMode::Rename,
            existing_target: None,
        }
    }

    #[test]
    fn priorities_depend_on_bytes_count_and_available_workers() {
        assert_eq!(priority_cutoff(0, 1, 1), 1 << 20);
        assert_eq!(priority_cutoff(63 << 20, 32, 4), 2 << 20);
        assert_eq!(priority_cutoff(63 << 20, 32, 8), 1 << 20);
        assert_eq!(priority_cutoff(63 << 20, 1056, 4), 3 << 20);
        assert_eq!(priority_cutoff(2 * u64::MAX as u128, 2, 2), 16 << 20);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn affinity_depends_on_locality_and_total_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = vec![file("input", 1, 16 << 20); 2];
        for (i, f) in files.iter_mut().enumerate() {
            f.source = dir.path().join(format!("in{i}"));
            f.target = Some(dir.path().join(format!("out{i}")));
            std::fs::write(&f.source, []).unwrap();
        }
        let local = crate::platform::fs_ops::is_local_fs(dir.path());
        let plan = CopySchedule::new(&files, 2, None);
        assert_eq!(plan.prefer_performance, local && plan.workers > 1);
        assert!(!CopySchedule::new(&files, 1, None).prefer_performance);
        assert!(!CopySchedule::new(&files, 2, Some(1)).prefer_performance);
        files[1].snapshot.len -= 1;
        assert!(!CopySchedule::new(&files, 2, None).prefer_performance);
        files[1].snapshot.len += 1;
        files[1].snapshot.dev = 2;
        assert!(!CopySchedule::new(&files, 2, None).prefer_performance);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn short_copy_sizes_the_pool_without_counting_a_huge_file_twice() {
        let mut files = vec![file("a", 1, 4096); 8];
        assert_eq!(local_workers(&files, 8, true, 8), 1);
        files[0].snapshot.len = u64::MAX;
        assert_eq!(local_workers(&files, 8, true, 8), 2);
        assert_eq!(local_workers(&files, 1, true, 8), 1);
        assert_eq!(
            local_workers(&vec![file("m", 1, 128 << 10); 16], 8, true, 8),
            3
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_pool_respects_cpu_and_folder_contention() {
        let files = vec![file("e", 1, 0); 2048];
        assert_eq!(local_workers(&files, 64, true, 4), 4);
        assert_eq!(local_workers(&files, 64, false, 4), 8);
        assert_eq!(local_workers(&files, 64, true, 32), 8);
        assert_eq!(local_workers(&files, 16, false, 32), 16);
    }

    #[test]
    fn heavy_tail_starts_first_and_leaves_the_inventory_intact() {
        let mut files = vec![file("a/small", 1, 256 << 10); 128];
        files.push(file("a/medium", 1, 6 << 20));
        files.push(file("a/bigger", 1, 14 << 20));
        let queue = CopySchedule::new(&files, 4, None);
        assert_eq!(queue.workers, 4);
        assert!(std::ptr::eq(queue.files[0], &files[129]));
        assert!(std::ptr::eq(queue.files[1], &files[128]));
        assert_eq!(files[0].snapshot.len, 256 << 10);
        assert_eq!(queue.files.len(), files.len());
        for (planned, queued) in files[..128].iter().zip(&queue.files[2..]) {
            assert!(std::ptr::eq(planned, *queued));
        }
    }

    #[test]
    fn interleaving_preserves_every_item_and_breaks_ties_by_folder() {
        let files = [
            file("a/0", 1, 0),
            file("a/1", 1, 5 << 20),
            file("a/2", 1, 32),
            file("a/3", 1, 1),
            file("b/0", 1, 5 << 20),
            file("b/1", 1, 13),
            file("c/0", 1, 12 << 20),
        ];
        let queue = CopySchedule::new(&files, 8, None);
        assert_eq!(queue.workers, files.len());
        let actual: Vec<_> = queue
            .files
            .iter()
            .map(|f| f.source.to_str().unwrap())
            .collect();
        assert_eq!(actual, ["c/0", "b/0", "a/1", "a/0", "b/1", "a/2", "a/3"]);
    }

    #[test]
    fn a_btrfs_selection_may_include_other_volumes() {
        let mut files = vec![file("a/local", 1, 64 << 20); 12];
        let local = CopySchedule::new(&files, 32, Some(1));
        assert!(local.local_btrfs);
        assert_eq!(local.workers, 4);
        assert!(
            local
                .files
                .iter()
                .zip(&files)
                .all(|(a, b)| std::ptr::eq(*a, b))
        );

        files.push(file("b/foreign", 2, 8 << 20));
        let mixed = CopySchedule::new(&files, 32, Some(1));
        assert!(!mixed.local_btrfs);
        assert_eq!(mixed.workers, 8);
        assert_eq!(mixed.files[0].snapshot.dev, 2);
        assert_eq!(CopySchedule::new(&files, 2, Some(1)).workers, 2);
    }

    #[test]
    fn local_btrfs_keeps_large_files_first_if_cloning_is_unavailable() {
        let files = [
            file("a/empty", 1, 0),
            file("a/short", 1, 512),
            file("b/medium", 1, 8 << 20),
        ];
        let queue = CopySchedule::new(&files, 8, Some(1));
        assert!(queue.local_btrfs);
        assert!(std::ptr::eq(queue.files[0], &files[2]));
        assert!(std::ptr::eq(queue.files[1], &files[0]));
    }

    #[test]
    fn empty_and_serial_plans_do_not_need_reordering() {
        assert_eq!(CopySchedule::new(&[], 8, None).workers, 0);
        let files = [file("x", 1, 0), file("y", 1, u64::MAX)];
        assert_eq!(CopySchedule::new(&files[..1], 8, None).workers, 1);
        let serial = CopySchedule::new(&files, 1, None);
        assert_eq!(serial.workers, 1);
        assert_eq!(serial.files[0].snapshot.len, 0);
    }
}
