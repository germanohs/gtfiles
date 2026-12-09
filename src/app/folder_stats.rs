use crate::core::operation_progress::CancelToken;
use crossbeam_channel::{unbounded, RecvTimeoutError};
use jiff::Timestamp;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderScanState {
    Reading,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct FolderMetadata {
    pub path: PathBuf,
    pub is_directory: bool,
    pub created: Option<Timestamp>,
    pub modified: Option<Timestamp>,
    pub mode: u32,
}

#[derive(Debug, Clone)]
pub struct FolderStatistics {
    pub metadata: Option<FolderMetadata>,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub skipped_links: u64,
    pub errors: u64,
    pub error_samples: Vec<String>,
    pub current_folder: String,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub elapsed: Duration,
    pub state: FolderScanState,
}

impl FolderStatistics {
    pub fn is_partial(&self) -> bool {
        self.state != FolderScanState::Completed || self.errors > 0 || self.skipped_links > 0
    }
}

pub struct FolderStatisticsService;

impl FolderStatisticsService {
    /// Read-only metadata aggregation with 1..=32 dedicated worker threads and no per-file inventory.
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
        let workers = workers.clamp(1, crate::core::parallel::MAX_PARALLEL);
        let interval = Duration::from_secs(refresh_interval_seconds.clamp(1, 2));
        let started_at = Timestamp::now();
        let clock = Instant::now();

        let files = Arc::new(AtomicU64::new(0));
        let folders = Arc::new(AtomicU64::new(0));
        let bytes = Arc::new(AtomicU64::new(0));
        let links = Arc::new(AtomicU64::new(0));
        let errors = Arc::new(AtomicU64::new(0));
        let error_samples = Arc::new(Mutex::new(Vec::<String>::new()));
        let current_folder = Arc::new(Mutex::new(path.to_string_lossy().into_owned()));
        let metadata_slot = Arc::new(Mutex::new(None::<FolderMetadata>));
        let cb: Option<Arc<dyn Fn(FolderStatistics) + Send + Sync>> =
            on_progress.map(|f| Arc::new(f) as _);

        let make_snapshot = {
            let files = Arc::clone(&files);
            let folders = Arc::clone(&folders);
            let bytes = Arc::clone(&bytes);
            let links = Arc::clone(&links);
            let errors = Arc::clone(&errors);
            let error_samples = Arc::clone(&error_samples);
            let current_folder = Arc::clone(&current_folder);
            let metadata_slot = Arc::clone(&metadata_slot);
            move |state: FolderScanState| FolderStatistics {
                metadata: metadata_slot.lock().unwrap().clone(),
                files: files.load(Ordering::Relaxed),
                folders: folders.load(Ordering::Relaxed),
                bytes: bytes.load(Ordering::Relaxed),
                skipped_links: links.load(Ordering::Relaxed),
                errors: errors.load(Ordering::Relaxed),
                error_samples: error_samples.lock().unwrap().clone(),
                current_folder: current_folder.lock().unwrap().clone(),
                started_at,
                finished_at: if state == FolderScanState::Reading {
                    None
                } else {
                    Some(Timestamp::now())
                },
                elapsed: clock.elapsed(),
                state,
            }
        };

        let record_error = |item: &Path, msg: String| {
            let count = errors.fetch_add(1, Ordering::Relaxed) + 1;
            if count <= 12 {
                let mut guard = error_samples.lock().unwrap();
                if guard.len() < 12 {
                    guard.push(format!("{}: {msg}", item.display()));
                }
            }
        };

        if let Some(ref f) = cb {
            f(make_snapshot(FolderScanState::Reading));
        }

        // Periodic reporting thread.
        let report_stop = Arc::new((Mutex::new(false), Condvar::new()));
        let report_thread = cb.as_ref().map(|cb_arc| {
            let cb_arc = Arc::clone(cb_arc);
            let snap_fn = make_snapshot.clone();
            let stop = Arc::clone(&report_stop);
            thread::Builder::new()
                .name("gt-stats-reporter".to_string())
                .spawn(move || {
                    let (lock, cvar) = &*stop;
                    let mut stopped = lock.lock().unwrap();
                    while !*stopped {
                        let (guard, timeout) = cvar.wait_timeout(stopped, interval).unwrap();
                        stopped = guard;
                        if *stopped {
                            break;
                        }
                        if timeout.timed_out() {
                            drop(stopped);
                            cb_arc(snap_fn(FolderScanState::Reading));
                            stopped = lock.lock().unwrap();
                        }
                    }
                })
                .ok()
        });

        let mut cancelled = false;
        if cancel.is_cancelled() {
            cancelled = true;
        } else {
            let full_path = fs::canonicalize(path)
                .ok()
                // Keep symlink path intact if root itself is a symlink!
                .filter(|_| {
                    fs::symlink_metadata(path)
                        .map(|m| !m.file_type().is_symlink())
                        .unwrap_or(false)
                })
                .unwrap_or_else(|| normalize_absolute(path));

            match fs::symlink_metadata(&full_path) {
                Err(err) => record_error(path, err.to_string()),
                Ok(meta) => {
                    let is_symlink = crate::platform::fs_ops::is_link_or_reparse(&meta);
                    let is_directory = meta.is_dir();
                    *metadata_slot.lock().unwrap() = Some(FolderMetadata {
                        path: full_path.clone(),
                        is_directory,
                        created: meta.created().ok().and_then(|t| Timestamp::try_from(t).ok()),
                        modified: meta.modified().ok().and_then(|t| Timestamp::try_from(t).ok()),
                        mode: crate::platform::fs_ops::file_mode(&meta),
                    });

                    if is_symlink {
                        links.fetch_add(1, Ordering::Relaxed);
                    } else if !is_directory {
                        bytes.fetch_add(meta.len(), Ordering::Relaxed);
                        files.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let (tx, rx) = unbounded::<Option<PathBuf>>();
                        let pending = Arc::new(AtomicUsize::new(1));
                        let done = Arc::new(AtomicBoolFlag::new());
                        let _ = tx.send(Some(full_path));

                        let mut handles = Vec::with_capacity(workers);
                        for worker_idx in 0..workers {
                            let tx = tx.clone();
                            let rx = rx.clone();
                            let pending = Arc::clone(&pending);
                            let done = Arc::clone(&done);
                            let cancel = cancel.clone();
                            let files = Arc::clone(&files);
                            let folders = Arc::clone(&folders);
                            let bytes = Arc::clone(&bytes);
                            let links = Arc::clone(&links);
                            let errors = Arc::clone(&errors);
                            let error_samples = Arc::clone(&error_samples);
                            let current_folder = Arc::clone(&current_folder);

                            if let Ok(h) = thread::Builder::new()
                                .name(format!("gt-stats-{worker_idx}"))
                                .spawn(move || {
                                    while !cancel.is_cancelled() && !done.is_set() {
                                        let dir = match rx.recv_timeout(Duration::from_millis(25)) {
                                            Ok(Some(d)) => d,
                                            Ok(None) => break,
                                            Err(RecvTimeoutError::Timeout) => continue,
                                            Err(RecvTimeoutError::Disconnected) => break,
                                        };
                                        // RAII guard guarantees `pending` is decremented and idle workers wake immediately.
                                        struct PendingGuard {
                                            pending: Arc<AtomicUsize>,
                                            done: Arc<AtomicBoolFlag>,
                                            tx: crossbeam_channel::Sender<Option<PathBuf>>,
                                            wake_count: usize,
                                        }
                                        impl Drop for PendingGuard {
                                            fn drop(&mut self) {
                                                if self.pending.fetch_sub(1, Ordering::AcqRel) == 1
                                                {
                                                    self.done.set();
                                                    for _ in 0..self.wake_count {
                                                        let _ = self.tx.send(None);
                                                    }
                                                }
                                            }
                                        }
                                        let _guard = PendingGuard {
                                            pending: Arc::clone(&pending),
                                            done: Arc::clone(&done),
                                            tx: tx.clone(),
                                            wake_count: workers,
                                        };

                                        if cancel.is_cancelled() {
                                            break;
                                        }
                                        if let Ok(mut cur) = current_folder.try_lock() {
                                            *cur = dir.to_string_lossy().into_owned();
                                        }

                                        // Re-verify queued dir isn't a symlink.
                                        match fs::symlink_metadata(&dir) {
                                            Ok(m) if m.file_type().is_symlink() => {
                                                links.fetch_add(1, Ordering::Relaxed);
                                                continue;
                                            }
                                            Err(err) => {
                                                let count =
                                                    errors.fetch_add(1, Ordering::Relaxed) + 1;
                                                if count <= 12 {
                                                    let mut guard = error_samples.lock().unwrap();
                                                    if guard.len() < 12 {
                                                        guard.push(format!(
                                                            "{}: {err}",
                                                            dir.display()
                                                        ));
                                                    }
                                                }
                                                continue;
                                            }
                                            Ok(_) => {}
                                        }

                                        let entries = match fs::read_dir(&dir) {
                                            Ok(rd) => rd,
                                            Err(err) => {
                                                let count =
                                                    errors.fetch_add(1, Ordering::Relaxed) + 1;
                                                if count <= 12 {
                                                    let mut guard = error_samples.lock().unwrap();
                                                    if guard.len() < 12 {
                                                        guard.push(format!(
                                                            "{}: {err}",
                                                            dir.display()
                                                        ));
                                                    }
                                                }
                                                continue;
                                            }
                                        };

                                        for entry_res in entries {
                                            if cancel.is_cancelled() {
                                                break;
                                            }
                                            let entry = match entry_res {
                                                Ok(e) => e,
                                                Err(err) => {
                                                    let count =
                                                        errors.fetch_add(1, Ordering::Relaxed) + 1;
                                                    if count <= 12 {
                                                        let mut guard =
                                                            error_samples.lock().unwrap();
                                                        if guard.len() < 12 {
                                                            guard.push(format!(
                                                                "{}: {err}",
                                                                dir.display()
                                                            ));
                                                        }
                                                    }
                                                    continue;
                                                }
                                            };
                                            let entry_path = entry.path();
                                            match entry.file_type() {
                                                Ok(ft) if ft.is_symlink() => {
                                                    links.fetch_add(1, Ordering::Relaxed);
                                                }
                                                Ok(ft) if ft.is_dir() => {
                                                    folders.fetch_add(1, Ordering::Relaxed);
                                                    pending.fetch_add(1, Ordering::AcqRel);
                                                    if tx.send(Some(entry_path)).is_err() {
                                                        pending.fetch_sub(1, Ordering::AcqRel);
                                                    }
                                                }
                                                Ok(_) => match entry.metadata() {
                                                    Ok(meta) => {
                                                        bytes.fetch_add(
                                                            meta.len(),
                                                            Ordering::Relaxed,
                                                        );
                                                        files.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    Err(err) => {
                                                        let count =
                                                            errors.fetch_add(1, Ordering::Relaxed)
                                                                + 1;
                                                        if count <= 12 {
                                                            let mut guard =
                                                                error_samples.lock().unwrap();
                                                            if guard.len() < 12 {
                                                                guard.push(format!(
                                                                    "{}: {err}",
                                                                    entry_path.display()
                                                                ));
                                                            }
                                                        }
                                                    }
                                                },
                                                Err(err) => {
                                                    let count =
                                                        errors.fetch_add(1, Ordering::Relaxed) + 1;
                                                    if count <= 12 {
                                                        let mut guard =
                                                            error_samples.lock().unwrap();
                                                        if guard.len() < 12 {
                                                            guard.push(format!(
                                                                "{}: {err}",
                                                                entry_path.display()
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                })
                            {
                                handles.push(h);
                            }
                        }
                        drop(tx);
                        for h in handles {
                            let _ = h.join();
                        }
                        if cancel.is_cancelled() {
                            cancelled = true;
                        }
                    }
                }
            }
        }

        // Stop reporting thread before publishing authoritative final snapshot.
        {
            let (lock, cvar) = &*report_stop;
            let mut stopped = lock.lock().unwrap();
            *stopped = true;
            cvar.notify_all();
        }
        if let Some(Some(handle)) = report_thread {
            let _ = handle.join();
        }

        let final_state = if cancelled || cancel.is_cancelled() {
            FolderScanState::Cancelled
        } else {
            FolderScanState::Completed
        };
        let result = make_snapshot(final_state);
        if let Some(ref f) = cb {
            f(result.clone());
        }
        result
    }
}

struct AtomicBoolFlag(std::sync::atomic::AtomicBool);

impl AtomicBoolFlag {
    fn new() -> Self {
        Self(std::sync::atomic::AtomicBool::new(false))
    }
    fn set(&self) {
        self.0.store(true, Ordering::Release);
    }
    fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

fn normalize_absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| crate::platform::paths::fallback_root())
            .join(path)
    }
}
