//! Contagem de arquivos, pastas e bytes de uma seleção, para a janela de propriedades.
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::operation_progress::{CancelToken, PeriodicReporter};
use crate::core::parallel::{IoJob, ScanErrors, WalkDecision, WalkEntry, walk_roots};
use crate::platform::fs_ops::is_link_or_reparse;
use crate::platform::storage::mount_points;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderScanState {
    Reading,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct FolderStatistics {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// Links e pontos de montagem que a contagem não seguiu.
    pub skipped_links: u64,
    pub errors: u64,
    pub error_samples: Vec<String>,
    pub current_folder: String,
    pub elapsed: Duration,
    pub state: FolderScanState,
}

impl FolderStatistics {
    pub fn is_partial(&self) -> bool {
        self.state != FolderScanState::Completed || self.errors > 0 || self.skipped_links > 0
    }
}

#[derive(Default)]
struct Counters {
    files: AtomicU64,
    folders: AtomicU64,
    bytes: AtomicU64,
    links: AtomicU64,
    errors: ScanErrors,
    current: Mutex<PathBuf>,
}

impl Counters {
    fn snapshot(&self, started: Instant, state: FolderScanState) -> FolderStatistics {
        FolderStatistics {
            files: self.files.load(Ordering::Relaxed),
            folders: self.folders.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            skipped_links: self.links.load(Ordering::Relaxed),
            errors: self.errors.count(),
            error_samples: self.errors.samples(),
            current_folder: self.current.lock().unwrap().to_string_lossy().into_owned(),
            elapsed: started.elapsed(),
            state,
        }
    }

    /// Conta um arquivo ou link da seleção; uma pasta é devolvida para ser varrida.
    fn add_root(&self, path: PathBuf) -> Option<PathBuf> {
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) => {
                self.errors.record(&path, err);
                return None;
            }
        };
        if is_link_or_reparse(&meta) {
            self.links.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if !meta.is_dir() {
            self.files.fetch_add(1, Ordering::Relaxed);
            self.bytes.fetch_add(meta.len(), Ordering::Relaxed);
            return None;
        }
        // Montagens têm caminho real; no Windows não há tabela e canonicalize daria \\?\.
        #[cfg(unix)]
        let path = path.canonicalize().unwrap_or(path);
        Some(path)
    }

    fn enter(&self, dir: &Path) -> bool {
        if let Ok(mut current) = self.current.try_lock() {
            dir.clone_into(&mut current);
        }
        // A pasta pode ter sido substituída por um link enquanto estava na fila.
        match fs::symlink_metadata(dir) {
            Ok(meta) if is_link_or_reparse(&meta) => {
                self.links.fetch_add(1, Ordering::Relaxed);
                false
            }
            Ok(_) => true,
            Err(err) => {
                self.errors.record(dir, err);
                false
            }
        }
    }
}

/// Contagem de um leitor, somada aos totais em grupos para não disputar os contadores.
#[derive(Default)]
struct LocalCounts {
    files: u64,
    folders: u64,
    bytes: u64,
    links: u64,
    pending: u32,
}

impl LocalCounts {
    fn visit(
        &mut self,
        entry: &WalkEntry<'_>,
        mounts: &HashSet<PathBuf>,
        stats: &Counters,
    ) -> WalkDecision {
        let mut decision = WalkDecision::Skip;
        // Montagens contam como links, como já acontece no Windows.
        if entry.file_type.is_symlink()
            || (entry.file_type.is_dir() && mounts.contains(&entry.path()))
        {
            self.links += 1;
        } else if entry.file_type.is_dir() {
            self.folders += 1;
            decision = WalkDecision::Descend;
        } else {
            match entry.entry.metadata() {
                Ok(meta) => {
                    self.files += 1;
                    self.bytes += meta.len();
                }
                Err(err) => stats.errors.record(&entry.path(), err),
            }
        }
        self.pending += 1;
        if self.pending >= 64 {
            self.flush(stats);
        }
        decision
    }

    fn flush(&mut self, stats: &Counters) {
        let counts = std::mem::take(self);
        for (total, count) in [
            (&stats.files, counts.files),
            (&stats.folders, counts.folders),
            (&stats.bytes, counts.bytes),
            (&stats.links, counts.links),
        ] {
            if count > 0 {
                total.fetch_add(count, Ordering::Relaxed);
            }
        }
    }
}

pub struct FolderStatisticsService;

impl FolderStatisticsService {
    /// Estatísticas de uma pasta ou de um arquivo, sem inventário por arquivo.
    pub fn scan<F>(
        path: &Path,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        on_progress: Option<F>,
    ) -> FolderStatistics
    where
        F: Fn(FolderStatistics) + Send + Sync + 'static,
    {
        Self::scan_roots(
            vec![path.to_owned()],
            workers,
            cancel,
            refresh_interval_seconds,
            on_progress,
        )
    }

    /// O limite de threads vale para a seleção inteira, independentemente do número de pastas.
    pub(crate) fn scan_roots<F>(
        paths: Vec<PathBuf>,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        on_progress: Option<F>,
    ) -> FolderStatistics
    where
        F: Fn(FolderStatistics) + Send + Sync + 'static,
    {
        // Lida uma vez por varredura; entrar em /proc, /run ou na rede infla o total ou trava.
        Self::scan_within(
            paths,
            &mount_points(),
            workers,
            cancel,
            refresh_interval_seconds,
            on_progress,
        )
    }

    /// Corpo de `scan_roots` com a tabela de montagens recebida, para os testes.
    fn scan_within<F>(
        paths: Vec<PathBuf>,
        mounts: &HashSet<PathBuf>,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        on_progress: Option<F>,
    ) -> FolderStatistics
    where
        F: Fn(FolderStatistics) + Send + Sync + 'static,
    {
        let job = IoJob::start();
        let started = Instant::now();
        let stats = Arc::new(Counters {
            current: Mutex::new(paths.first().cloned().unwrap_or_default()),
            ..Default::default()
        });
        let callback = on_progress.map(Arc::new);
        let reporter = callback.as_ref().map(|cb| {
            let cb = Arc::clone(cb);
            let stats = Arc::clone(&stats);
            cb(stats.snapshot(started, FolderScanState::Reading));
            PeriodicReporter::start("gt-stats-reporter", refresh_interval_seconds, move || {
                cb(stats.snapshot(started, FolderScanState::Reading));
            })
        });

        let dirs = paths
            .into_iter()
            .take_while(|_| !cancel.is_cancelled())
            .filter_map(|path| stats.add_root(path))
            .collect();
        let leftovers = walk_roots(
            dirs,
            job.budget(workers),
            true,
            &cancel,
            |dir| stats.enter(dir),
            |entry, local: &mut LocalCounts| local.visit(entry, mounts, &stats),
            |path, err| stats.errors.record(path, err),
        );
        for mut local in leftovers {
            local.flush(&stats);
        }

        drop(reporter);
        let state = if cancel.is_cancelled() {
            FolderScanState::Cancelled
        } else {
            FolderScanState::Completed
        };
        let result = stats.snapshot(started, state);
        if let Some(cb) = callback {
            cb(result.clone());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_roots_share_totals_and_one_final_update() {
        let temp = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for i in 0..128 {
            let root = temp.path().join(i.to_string());
            fs::create_dir_all(root.join("sub")).unwrap();
            fs::write(root.join("sub/file"), b"abc").unwrap();
            roots.push(root);
        }
        roots.extend((0..20).map(|i| temp.path().join(format!("missing{i}"))));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let seen = updates.clone();
        let stats = FolderStatisticsService::scan_roots(
            roots,
            4,
            CancelToken::new(),
            1,
            Some(move |s: FolderStatistics| seen.lock().unwrap().push(s.state)),
        );
        assert_eq!((stats.files, stats.folders, stats.bytes), (128, 128, 384));
        assert_eq!((stats.errors, stats.error_samples.len()), (20, 12));
        let states = updates.lock().unwrap();
        assert_eq!(states.last(), Some(&FolderScanState::Completed));
        assert!(
            states.len() >= 2
                && states[..states.len() - 1]
                    .iter()
                    .all(|s| *s == FolderScanState::Reading)
        );
    }

    #[test]
    fn cancelled_before_scan_never_enters_a_root() {
        let token = CancelToken::new();
        token.cancel();
        let stats = FolderStatisticsService::scan::<fn(_)>(Path::new("missing"), 4, token, 1, None);
        assert_eq!(stats.state, FolderScanState::Cancelled);
        assert_eq!((stats.files, stats.errors), (0, 0));
    }

    #[test]
    fn mounts_inside_the_selection_are_not_counted() {
        let temp = tempfile::tempdir().unwrap();
        // A varredura usa o caminho real (no macOS, /private/var).
        let root = temp.path().canonicalize().unwrap();
        let mount = root.join("montagem");
        fs::create_dir(&mount).unwrap();
        fs::write(mount.join("file"), b"abc").unwrap();
        fs::write(root.join("own"), b"ab").unwrap();
        // A própria raiz também é ponto de montagem e continua contada.
        let mounts = HashSet::from([root.clone(), mount]);
        let stats = FolderStatisticsService::scan_within::<fn(_)>(
            vec![root],
            &mounts,
            2,
            CancelToken::new(),
            1,
            None,
        );
        assert_eq!(
            (stats.files, stats.folders, stats.bytes, stats.skipped_links),
            (1, 0, 2, 1)
        );
    }
}
