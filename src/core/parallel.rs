//! Primitivas de paralelismo do GT Files 4.
//!
//! * [`for_each_batched`]: distribui uma fatia entre N threads com `std::thread::scope`
//!   (sem `Arc`/`clone` do conjunto inteiro, sem alocação por item), pegando lotes por
//!   `fetch_add` atômico — o mesmo padrão "work-claiming" para cópia, exclusão e criação de pastas.
//! * [`par_walk`]: varredura recursiva de diretórios em paralelo (pilha compartilhada + N threads),
//!   usando `DirEntry::file_type()` (d_type, zero `statx`) e `DirEntry::metadata()` (`statx` relativo
//!   ao descritor da pasta) — ideal para SSD NVMe PCIe 4.0/5.0, que só entrega todo o seu throughput
//!   com muitas requisições de metadados simultâneas (fila profunda).
use crate::core::operation_progress::CancelToken;
use std::fs::{self, DirEntry, FileType};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

/// Limite superior de threads de E/S configuráveis (scanners/workers).
pub const MAX_PARALLEL: usize = 64;

/// Threads lógicas disponíveis (núcleos × SMT), com piso 1.
pub fn available_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1)
}

/// Threads recomendadas para E/S de metadados/arquivos em NVMe: 2× as threads lógicas
/// (o kernel bloqueia em E/S; mais requisições em voo = fila mais profunda), limitado a [`MAX_PARALLEL`].
pub fn recommended_io_threads() -> usize {
    (available_threads() * 2).clamp(2, MAX_PARALLEL)
}

/// Concurrent searches and copies share the machine; user settings remain upper limits.
static ACTIVE_JOBS: AtomicUsize = AtomicUsize::new(0);
pub(crate) struct IoJob;
impl IoJob {
    pub fn start() -> Self {
        ACTIVE_JOBS.fetch_add(1, Ordering::Relaxed);
        Self
    }
    pub fn budget(&self, requested: usize) -> usize {
        let jobs = ACTIVE_JOBS.load(Ordering::Relaxed).max(1);
        requested.clamp(1, MAX_PARALLEL).div_ceil(jobs)
    }
}
impl Drop for IoJob {
    fn drop(&mut self) {
        ACTIVE_JOBS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Processa `items` com até `workers` threads em lotes de `batch` itens.
/// `init` cria um estado por thread (ex.: buffers/copiador nativo) reutilizado em todos os itens.
/// A cancelamento é verificado antes de cada item.
pub fn for_each_batched<T, S, I, F>(
    items: &[T],
    workers: usize,
    batch: usize,
    cancel: &CancelToken,
    thread_name: &str,
    init: I,
    f: F,
) where
    T: Sync,
    I: Fn() -> S + Sync,
    F: Fn(&mut S, &T) + Sync,
{
    if items.is_empty() {
        return;
    }
    let batch = batch.max(1);
    let batches = items.len().div_ceil(batch);
    let workers = workers.clamp(1, MAX_PARALLEL).min(batches);
    let next = AtomicUsize::new(0);

    let run = |state: &mut S| {
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let b = next.fetch_add(1, Ordering::Relaxed);
            if b >= batches {
                return;
            }
            let start = b * batch;
            let end = (start + batch).min(items.len());
            for item in &items[start..end] {
                if cancel.is_cancelled() {
                    return;
                }
                f(state, item);
            }
        }
    };

    if workers == 1 {
        let mut state = init();
        run(&mut state);
        return;
    }

    std::thread::scope(|scope| {
        for idx in 0..workers {
            let run = &run;
            let init = &init;
            let spawned = std::thread::Builder::new()
                .name(format!("{thread_name}-{idx}"))
                .spawn_scoped(scope, move || {
                    let mut state = init();
                    run(&mut state);
                });
            if spawned.is_err() && idx == 0 {
                // Sem threads disponíveis: executa no chamador para nunca perder trabalho.
                let mut state = init();
                run(&mut state);
            }
        }
    });
}

/// Entrada entregue ao visitante de [`par_walk`].
pub struct WalkEntry<'a> {
    pub entry: &'a DirEntry,
    pub file_type: FileType,
    pub depth: usize,
    pub worker_id: usize,
}

impl WalkEntry<'_> {
    pub fn path(&self) -> PathBuf {
        self.entry.path()
    }
}

/// O que o visitante decide para cada subpasta encontrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkDecision {
    /// Entrar na subpasta (somente pastas reais; links simbólicos nunca são seguidos).
    Descend,
    /// Não entrar.
    Skip,
}

/// Conta todas as falhas, limitando tanto as mensagens quanto a contenção entre leitores.
#[derive(Default)]
pub(crate) struct ScanErrors {
    count: AtomicU64,
    samples: Mutex<Vec<String>>,
}

impl ScanErrors {
    pub fn record(&self, path: &Path, error: impl std::fmt::Display) {
        if self.count.fetch_add(1, Ordering::Relaxed) < 12 {
            self.samples
                .lock()
                .unwrap()
                .push(format!("{}: {error}", path.display()));
        }
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub fn samples(&self) -> Vec<String> {
        self.samples.lock().unwrap().clone()
    }
}

struct WalkQueue<T> {
    stack: Vec<T>,
    active: usize,
}

/// Uma única fila para todas as raízes. `enter` permite revalidar uma pasta
/// entre a descoberta da entrada e a leitura efetiva.
pub(crate) fn walk_roots<S: Default + Send>(
    roots: Vec<PathBuf>,
    threads: usize,
    recursive: bool,
    cancel: &CancelToken,
    enter: impl Fn(&Path) -> bool + Sync,
    visit: impl Fn(&WalkEntry<'_>, &mut S) -> WalkDecision + Sync,
    on_error: impl Fn(&Path, &io::Error) + Sync,
) -> Vec<S> {
    let roots = roots.into_iter().map(|p| (p, 0)).collect();
    walk_jobs(
        roots,
        if recursive { threads } else { 1 },
        cancel,
        |worker_id, state, (dir, depth), enqueue| {
            if !enter(&dir) {
                return;
            }
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(err) => return on_error(&dir, &err),
            };
            for entry in entries {
                if cancel.is_cancelled() {
                    break;
                }
                let entry = match entry {
                    Ok(e) => e,
                    Err(err) => {
                        on_error(&dir, &err);
                        continue;
                    }
                };
                let file_type = match entry.file_type() {
                    Ok(ft) => ft,
                    Err(err) => {
                        on_error(&entry.path(), &err);
                        continue;
                    }
                };
                let decision = visit(
                    &WalkEntry {
                        entry: &entry,
                        file_type,
                        depth: depth + 1,
                        worker_id,
                    },
                    state,
                );
                if recursive
                    && file_type.is_dir()
                    && !file_type.is_symlink()
                    && decision == WalkDecision::Descend
                {
                    enqueue((entry.path(), depth + 1));
                }
            }
        },
    )
}

/// Uma fila recursiva para leitura comum e para o inventário nativo de operações.
/// Cada leitor acumula seu próprio resultado. A fila só termina quando nenhum
/// leitor ainda pode produzir subpastas. O chamador também participa da leitura.
pub(crate) fn walk_jobs<T: Send, S: Send + Default>(
    roots: Vec<T>,
    threads: usize,
    cancel: &CancelToken,
    visit: impl Fn(usize, &mut S, T, &mut dyn FnMut(T)) + Sync,
) -> Vec<S> {
    if roots.is_empty() || cancel.is_cancelled() {
        return Vec::new();
    }
    let threads = threads.clamp(1, MAX_PARALLEL);
    let queue = Mutex::new(WalkQueue {
        stack: roots,
        active: 0,
    });
    let ready = Condvar::new();

    let worker = |id| {
        // Um leitor em pânico não pode deixar os outros esperando por ele.
        struct CancelOnPanic<'a>(&'a CancelToken);
        impl Drop for CancelOnPanic<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.cancel();
                }
            }
        }
        let _guard = CancelOnPanic(cancel);
        let mut result = S::default();
        let mut local = Vec::new();
        let mut has_active = false;
        loop {
            let job = if has_active && !cancel.is_cancelled() && !local.is_empty() {
                local.pop().unwrap()
            } else {
                let mut notify_all = false;
                let next_job = {
                    let mut q = queue.lock().unwrap();
                    if has_active {
                        q.active -= 1;
                        has_active = false;
                        if !local.is_empty() {
                            q.stack.append(&mut local);
                            notify_all = true;
                        }
                    }
                    while !cancel.is_cancelled() && q.stack.is_empty() && q.active > 0 {
                        q = ready
                            .wait_timeout(q, std::time::Duration::from_millis(50))
                            .unwrap()
                            .0;
                    }
                    if cancel.is_cancelled() || q.stack.is_empty() {
                        if q.active == 0 {
                            notify_all = true;
                        }
                        None
                    } else {
                        q.active += 1;
                        has_active = true;
                        q.stack.pop()
                    }
                };
                if notify_all {
                    ready.notify_all();
                }
                match next_job {
                    Some(j) => j,
                    None => return result,
                }
            };
            visit(id, &mut result, job, &mut |child| {
                local.push(child);
                if threads > 1 && local.len() == 16 {
                    {
                        queue.lock().unwrap().stack.append(&mut local);
                    }
                    ready.notify_all();
                }
            });
            if threads > 1 && local.len() > 1 {
                let keep = local.pop().unwrap();
                {
                    queue.lock().unwrap().stack.append(&mut local);
                }
                ready.notify_all();
                local.push(keep);
            }
        }
    };

    std::thread::scope(|scope| {
        let handles: Vec<_> = (1..threads)
            .filter_map(|idx| {
                let worker = &worker;
                std::thread::Builder::new()
                    .name(format!("gt-walk-{idx}"))
                    .spawn_scoped(scope, move || worker(idx))
                    .ok()
            })
            .collect();
        let mut results = vec![worker(0)];
        for handle in handles {
            results.push(handle.join().expect("gt-walk"));
        }
        results
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn for_each_batched_visits_every_item_once() {
        let items: Vec<u64> = (0..10_000).collect();
        let sum = AtomicU64::new(0);
        let count = AtomicU64::new(0);
        for_each_batched(
            &items,
            16,
            37,
            &CancelToken::new(),
            "t",
            || (),
            |_, v| {
                sum.fetch_add(*v, Ordering::Relaxed);
                count.fetch_add(1, Ordering::Relaxed);
            },
        );
        assert_eq!(count.load(Ordering::Relaxed), 10_000);
        assert_eq!(sum.load(Ordering::Relaxed), (0..10_000u64).sum::<u64>());
    }

    #[test]
    fn walk_roots_finds_all_entries() {
        let dir = std::env::temp_dir().join(format!("gt-walk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for a in 0..8 {
            for b in 0..8 {
                let d = dir.join(format!("a{a}")).join(format!("b{b}"));
                fs::create_dir_all(&d).unwrap();
                for f in 0..5 {
                    fs::write(d.join(format!("f{f}.txt")), b"x").unwrap();
                }
            }
        }
        let files = AtomicU64::new(0);
        let dirs = AtomicU64::new(0);
        walk_roots(
            vec![dir.clone()],
            8,
            true,
            &CancelToken::new(),
            |_| true,
            |e, _: &mut ()| {
                if e.file_type.is_dir() {
                    dirs.fetch_add(1, Ordering::Relaxed);
                } else {
                    files.fetch_add(1, Ordering::Relaxed);
                }
                WalkDecision::Descend
            },
            |_, _| {},
        );
        assert_eq!(files.load(Ordering::Relaxed), 8 * 8 * 5);
        assert_eq!(dirs.load(Ordering::Relaxed), 8 + 64);
        let _ = fs::remove_dir_all(&dir);
    }
}
