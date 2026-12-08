use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationPhase {
    Scanning,
    Preparing,
    Copying,
    Deleting,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperationProgress {
    pub phase: OperationPhase,
    pub total_files: u64,
    pub total_directories: u64,
    pub total_bytes: u64,
    pub completed_files: u64,
    pub completed_directories: u64,
    pub completed_bytes: u64,
    pub in_flight_bytes: u64,
    pub errors: u64,
    pub bytes_per_second: f64,
    pub files_per_second: f64,
    pub elapsed: Duration,
    pub current_file: String,
}

impl OperationProgress {
    pub fn progress_bytes(&self) -> u64 {
        self.completed_bytes
            .saturating_add(self.in_flight_bytes)
            .min(self.total_bytes)
    }

    pub fn is_indeterminate(&self) -> bool {
        self.phase == OperationPhase::Scanning
    }

    pub fn percent(&self) -> f64 {
        if matches!(self.phase, OperationPhase::Scanning | OperationPhase::Preparing) {
            return 0.0;
        }
        let all_done = self.completed_files == self.total_files
            && self.completed_directories == self.total_directories;
        if self.phase == OperationPhase::Completed && all_done && self.errors == 0 {
            return 100.0;
        }
        let raw = if self.total_bytes > 0 {
            self.progress_bytes() as f64 * 100.0 / self.total_bytes as f64
        } else if self.total_files + self.total_directories > 0 {
            (self.completed_files + self.completed_directories) as f64 * 100.0
                / (self.total_files + self.total_directories) as f64
        } else {
            0.0
        };
        // 100% is strictly reserved for error-free completion of all files and directories.
        raw.clamp(0.0, 99.9)
    }
}

#[derive(Debug, Clone)]
pub struct OperationResult {
    pub processed: u64,
    pub bytes: u64,
    pub cancelled: bool,
    pub errors: Vec<String>,
    pub final_progress: OperationProgress,
}

struct SamplingState {
    phase: OperationPhase,
    executing: bool,
    execution_at: Instant,
    sample_at: Instant,
    sample_bytes: u64,
    sample_files: u64,
}

/// Lock-free atomic counters avoid cross-thread mutex contention under 32 workers.
pub struct OperationMetrics {
    started: Instant,
    files: AtomicU64,
    directories: AtomicU64,
    bytes: AtomicU64,
    completed_files: AtomicU64,
    completed_directories: AtomicU64,
    completed_bytes: AtomicU64,
    in_flight_bytes: AtomicI64,
    io_bytes: AtomicU64,
    errors: AtomicU64,
    current_file: Mutex<String>,
    sampling: Mutex<SamplingState>,
}

impl OperationMetrics {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            files: AtomicU64::new(0),
            directories: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            completed_files: AtomicU64::new(0),
            completed_directories: AtomicU64::new(0),
            completed_bytes: AtomicU64::new(0),
            in_flight_bytes: AtomicI64::new(0),
            io_bytes: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            current_file: Mutex::new(String::new()),
            sampling: Mutex::new(SamplingState {
                phase: OperationPhase::Scanning,
                executing: false,
                execution_at: now,
                sample_at: now,
                sample_bytes: 0,
                sample_files: 0,
            }),
        }
    }

    pub fn found_file(&self, bytes: u64, path: &str) {
        self.files.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.try_set_current(path);
    }

    pub fn found_directory(&self, path: &str) {
        self.directories.fetch_add(1, Ordering::Relaxed);
        self.try_set_current(path);
    }

    pub fn error(&self) {
        self.errors.fetch_add(1, Ordering::Relaxed);
    }

    pub fn current(&self, path: &str) {
        self.try_set_current(path);
    }

    fn try_set_current(&self, path: &str) {
        // Non-blocking try_lock ensures hot worker threads never stall just to update the display label.
        if let Ok(mut guard) = self.current_file.try_lock() {
            guard.clear();
            guard.push_str(path);
        }
    }

    pub fn written(&self, bytes: u64) {
        self.in_flight_bytes
            .fetch_add(bytes as i64, Ordering::Relaxed);
        self.io_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn abandon(&self, bytes: u64) {
        self.in_flight_bytes
            .fetch_sub(bytes as i64, Ordering::Relaxed);
    }

    pub fn complete_file(&self, bytes: u64, deleting: bool) {
        self.completed_files.fetch_add(1, Ordering::Relaxed);
        self.completed_bytes.fetch_add(bytes, Ordering::Relaxed);
        if deleting {
            self.io_bytes.fetch_add(bytes, Ordering::Relaxed);
        } else {
            self.in_flight_bytes
                .fetch_sub(bytes as i64, Ordering::Relaxed);
        }
    }

    pub fn complete_directory(&self) {
        self.completed_directories.fetch_add(1, Ordering::Relaxed);
    }

    pub fn complete_deleted_file(&self, bytes: u64, path: &str) {
        self.completed_files.fetch_add(1, Ordering::Relaxed);
        self.completed_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.io_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.try_set_current(path);
    }

    pub fn set_phase(&self, phase: OperationPhase) {
        let mut st = self.sampling.lock().unwrap();
        st.phase = phase;
        if matches!(phase, OperationPhase::Copying | OperationPhase::Deleting) {
            let now = Instant::now();
            st.executing = true;
            st.execution_at = now;
            st.sample_at = now;
            st.sample_bytes = self.io_bytes.load(Ordering::Relaxed);
            st.sample_files = self.completed_files.load(Ordering::Relaxed);
        }
    }

    pub fn snapshot(&self) -> OperationProgress {
        self.snapshot_at(Instant::now())
    }

    pub fn snapshot_at(&self, now: Instant) -> OperationProgress {
        let mut st = self.sampling.lock().unwrap();
        let io_bytes = self.io_bytes.load(Ordering::Relaxed);
        let completed_files = self.completed_files.load(Ordering::Relaxed);
        let finished = matches!(st.phase, OperationPhase::Completed | OperationPhase::Cancelled);
        let ref_time = if finished && st.executing {
            st.execution_at
        } else {
            st.sample_at
        };
        let seconds = now.saturating_duration_since(ref_time).as_secs_f64();
        let (byte_rate, file_rate) = if st.executing && seconds > 0.0 {
            let delta_bytes = if finished {
                io_bytes
            } else {
                io_bytes.saturating_sub(st.sample_bytes)
            };
            let delta_files = if finished {
                completed_files
            } else {
                completed_files.saturating_sub(st.sample_files)
            };
            (delta_bytes as f64 / seconds, delta_files as f64 / seconds)
        } else {
            (0.0, 0.0)
        };
        st.sample_at = now;
        st.sample_bytes = io_bytes;
        st.sample_files = completed_files;
        let phase = st.phase;
        drop(st);

        let current_file = self
            .current_file
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let in_flight = self.in_flight_bytes.load(Ordering::Relaxed).max(0) as u64;

        OperationProgress {
            phase,
            total_files: self.files.load(Ordering::Relaxed),
            total_directories: self.directories.load(Ordering::Relaxed),
            total_bytes: self.bytes.load(Ordering::Relaxed),
            completed_files,
            completed_directories: self.completed_directories.load(Ordering::Relaxed),
            completed_bytes: self.completed_bytes.load(Ordering::Relaxed),
            in_flight_bytes: in_flight,
            errors: self.errors.load(Ordering::Relaxed),
            bytes_per_second: byte_rate,
            files_per_second: file_rate,
            elapsed: now.saturating_duration_since(self.started),
            current_file,
        }
    }
}

impl Default for OperationMetrics {
    fn default() -> Self {
        Self::new()
    }
}

pub type ProgressCallback = Arc<dyn Fn(OperationProgress) + Send + Sync>;

/// Periodic snapshot publisher driven by a dedicated lightweight timer thread (1s or 2s cadence).
pub struct OperationReporter {
    metrics: Arc<OperationMetrics>,
    callback: Option<ProgressCallback>,
    publish_lock: Arc<Mutex<()>>,
    stop_flag: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl OperationReporter {
    pub fn start(
        metrics: Arc<OperationMetrics>,
        callback: Option<ProgressCallback>,
        interval_seconds: u64,
    ) -> Self {
        let interval = Duration::from_secs(interval_seconds.clamp(1, 2));
        let publish_lock = Arc::new(Mutex::new(()));
        let stop_flag = Arc::new((Mutex::new(false), Condvar::new()));

        let mut reporter = Self {
            metrics: Arc::clone(&metrics),
            callback: callback.clone(),
            publish_lock: Arc::clone(&publish_lock),
            stop_flag: Arc::clone(&stop_flag),
            thread: None,
        };
        reporter.publish();

        let handle = thread::Builder::new()
            .name("gt-op-reporter".to_string())
            .spawn(move || {
                let (lock, cvar) = &*stop_flag;
                let mut stopped = lock.lock().unwrap();
                while !*stopped {
                    let (guard, timeout) = cvar.wait_timeout(stopped, interval).unwrap();
                    stopped = guard;
                    if *stopped {
                        break;
                    }
                    if timeout.timed_out() {
                        drop(stopped);
                        let _p = publish_lock.lock().unwrap();
                        let snap = metrics.snapshot();
                        if let Some(ref cb) = callback {
                            cb(snap);
                        }
                        stopped = lock.lock().unwrap();
                    }
                }
            })
            .ok();
        reporter.thread = handle;
        reporter
    }

    pub fn publish(&self) -> OperationProgress {
        let _p = self.publish_lock.lock().unwrap();
        let snap = self.metrics.snapshot();
        if let Some(ref cb) = self.callback {
            cb(snap.clone());
        }
        snap
    }

    pub fn stop(&mut self) {
        let (lock, cvar) = &*self.stop_flag;
        {
            let mut stopped = lock.lock().unwrap();
            *stopped = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for OperationReporter {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Shared cooperative cancellation flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
