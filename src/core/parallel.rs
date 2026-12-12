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
use std::sync::atomic::{AtomicUsize, Ordering};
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
        ACTIVE_JOBS.fetch_add(1,Ordering::Relaxed);
        Self
    }
    pub fn budget(&self, requested:usize)->usize {
        let jobs = ACTIVE_JOBS.load(Ordering::Relaxed).max(1);
        requested.clamp(1,MAX_PARALLEL).div_ceil(jobs)
    }
}
impl Drop for IoJob {
    fn drop(&mut self){ ACTIVE_JOBS.fetch_sub(1,Ordering::Relaxed); }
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

struct WalkQueue {
    stack: Vec<(PathBuf, usize)>,
    active: usize,
}

/// Varre `root` recursivamente com `threads` threads trabalhando sobre uma pilha compartilhada.
///
/// * `visit` é chamado para TODA entrada (arquivos, pastas, links), em qualquer thread;
///   o retorno decide se uma pasta deve ser varrida (`recursive = false` nunca desce).
/// * `on_error` recebe falhas de `read_dir`/entrada.
/// * Links simbólicos nunca são seguidos; pastas com `depth >= max_depth` não descem.
pub fn par_walk<V, E>(
    root: &Path,
    threads: usize,
    recursive: bool,
    cancel: &CancelToken,
    visit: V,
    on_error: E,
) where
    V: Fn(&WalkEntry<'_>) -> WalkDecision + Sync,
    E: Fn(&Path, &io::Error) + Sync,
{
    let queue = Mutex::new(WalkQueue {
        stack: vec![(root.to_path_buf(), 0)],
        active: 0,
    });
    let cvar = Condvar::new();
    let threads = if recursive {
        threads.clamp(1, MAX_PARALLEL)
    } else {
        1
    };

    let worker = |worker_id| {
        let mut local: Vec<(PathBuf, usize)> = Vec::new();
        loop {
            // Pega trabalho (ou termina quando a pilha está vazia e ninguém mais produz).
            let (dir, depth) = {
                let mut q = queue.lock().unwrap();
                loop {
                    if cancel.is_cancelled() {
                        cvar.notify_all();
                        return;
                    }
                    if let Some(job) = q.stack.pop() {
                        q.active += 1;
                        break job;
                    }
                    if q.active == 0 {
                        cvar.notify_all();
                        return;
                    }
                    q = cvar
                        .wait_timeout(q, std::time::Duration::from_millis(50))
                        .unwrap()
                        .0;
                }
            };

            match fs::read_dir(&dir) {
                Ok(rd) => {
                    for entry_res in rd {
                        if cancel.is_cancelled() {
                            break;
                        }
                        let entry = match entry_res {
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
                        let we = WalkEntry {
                            entry: &entry,
                            file_type,
                            depth: depth + 1,
                            worker_id,
                        };
                        let decision = visit(&we);
                        if recursive
                            && file_type.is_dir()
                            && !file_type.is_symlink()
                            && decision == WalkDecision::Descend
                        {
                            local.push((entry.path(), depth + 1));
                            if threads > 1 && local.len() == 16 {
                                queue.lock().unwrap().stack.append(&mut local);
                                cvar.notify_all();
                            }
                        }
                    }
                }
                Err(err) => on_error(&dir, &err),
            }

            let mut q = queue.lock().unwrap();
            q.active -= 1;
            if !local.is_empty() {
                q.stack.append(&mut local);
                cvar.notify_all();
            } else if q.active == 0 && q.stack.is_empty() {
                cvar.notify_all();
            }
        }
    };

    if threads == 1 {
        worker(0);
        return;
    }
    std::thread::scope(|scope| {
        for idx in 1..threads {
            let worker = &worker;
            let _ = std::thread::Builder::new()
                .name(format!("gt-walk-{idx}"))
                .spawn_scoped(scope, move || worker(idx));
        }
        // The caller participates even if no additional thread could start.
        worker(0);
    });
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
        for_each_batched(&items, 16, 37, &CancelToken::new(), "t", || (), |_, v| {
            sum.fetch_add(*v, Ordering::Relaxed);
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(count.load(Ordering::Relaxed), 10_000);
        assert_eq!(sum.load(Ordering::Relaxed), (0..10_000u64).sum::<u64>());
    }

    #[test]
    fn par_walk_finds_all_entries() {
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
        par_walk(
            &dir,
            8,
            true,
            &CancelToken::new(),
            |e| {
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
