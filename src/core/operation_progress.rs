//! Progresso, cancelamento e resultado das operações de arquivo.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OperationPhase {
    #[default]
    Scanning,
    Preparing,
    Copying,
    Deleting,
    ChangingPermissions,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OperationProgress {
    pub phase: OperationPhase,
    /// Executores escolhidos para a fila de arquivos, após o inventário.
    pub copy_workers: Option<usize>,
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

    /// O último bloco foi entregue, mas ainda há arquivos a sincronizar ou publicar.
    pub fn is_finishing_write(&self) -> bool {
        self.phase == OperationPhase::Copying
            && self.in_flight_bytes > 0
            && self.completed_files < self.total_files
            && self.progress_bytes() == self.total_bytes
    }

    pub fn percent(&self) -> f64 {
        if matches!(
            self.phase,
            OperationPhase::Scanning | OperationPhase::Preparing
        ) {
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
    /// Pares (origem, destino) das raízes criadas pela operação, com os nomes finais.
    /// Não inclui substituições, mesclas nem movimentos que mantiveram a origem.
    pub created: Vec<(PathBuf, PathBuf)>,
    pub cancelled: bool,
    pub errors: Vec<String>,
    pub final_progress: OperationProgress,
}

struct SamplingState {
    phase: OperationPhase,
    copy_workers: Option<usize>,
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
    sample_path: AtomicBool,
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
            sample_path: AtomicBool::new(true),
            current_file: Mutex::new(String::new()),
            sampling: Mutex::new(SamplingState {
                phase: OperationPhase::Scanning,
                copy_workers: None,
                executing: false,
                execution_at: now,
                sample_at: now,
                sample_bytes: 0,
                sample_files: 0,
            }),
        }
    }

    pub fn found_file(&self, bytes: u64, path: impl AsRef<Path>) {
        let n = self.files.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        if n & 63 == 0 && !path.as_ref().as_os_str().is_empty() {
            self.current_path(path.as_ref());
        }
    }

    pub fn found_directory(&self, path: impl AsRef<Path>) {
        let n = self.directories.fetch_add(1, Ordering::Relaxed);
        if n & 31 == 0 && !path.as_ref().as_os_str().is_empty() {
            self.current_path(path.as_ref());
        }
    }

    pub fn add_found_totals(&self, files: u64, directories: u64, bytes: u64) {
        if files > 0 {
            self.files.fetch_add(files, Ordering::Relaxed);
        }
        if directories > 0 {
            self.directories.fetch_add(directories, Ordering::Relaxed);
        }
        if bytes > 0 {
            self.bytes.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    pub fn error(&self) {
        self.errors.fetch_add(1, Ordering::Relaxed);
    }

    /// O painel lê um nome a cada atualização. Só o primeiro worker do intervalo
    /// converte o caminho e tenta atualizar a string compartilhada.
    pub(crate) fn current_path(&self, path: &Path) {
        // Non-blocking try_lock ensures hot worker threads never stall just to update the display label.
        if self.sample_path.load(Ordering::Relaxed)
            && self.sample_path.swap(false, Ordering::Relaxed)
            && let Ok(mut guard) = self.current_file.try_lock()
        {
            guard.clear();
            guard.push_str(&path.to_string_lossy());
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

    pub fn complete_deleted_file(&self, bytes: u64, path: impl AsRef<Path>) {
        let n = self.completed_files.fetch_add(1, Ordering::Relaxed);
        self.completed_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.io_bytes.fetch_add(bytes, Ordering::Relaxed);
        if n & 63 == 0 && !path.as_ref().as_os_str().is_empty() {
            self.current_path(path.as_ref());
        }
    }

    pub fn set_phase(&self, phase: OperationPhase) {
        let mut st = self.sampling.lock().unwrap();
        st.phase = phase;
        self.sample_path.store(true, Ordering::Relaxed);
        if matches!(
            phase,
            OperationPhase::Copying
                | OperationPhase::Deleting
                | OperationPhase::ChangingPermissions
        ) {
            let now = Instant::now();
            st.executing = true;
            st.execution_at = now;
            st.sample_at = now;
            st.sample_bytes = self.io_bytes.load(Ordering::Relaxed);
            st.sample_files = self.completed_files.load(Ordering::Relaxed);
        }
    }

    pub(crate) fn set_copy_workers(&self, workers: usize) {
        self.sampling.lock().unwrap().copy_workers = Some(workers);
    }

    pub fn snapshot(&self) -> OperationProgress {
        self.snapshot_at(Instant::now())
    }

    pub fn snapshot_at(&self, now: Instant) -> OperationProgress {
        let mut st = self.sampling.lock().unwrap();
        let io_bytes = self.io_bytes.load(Ordering::Relaxed);
        let completed_files = self.completed_files.load(Ordering::Relaxed);
        let finished = matches!(
            st.phase,
            OperationPhase::Completed | OperationPhase::Cancelled
        );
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
        let copy_workers = st.copy_workers;
        drop(st);

        let current_file = self
            .current_file
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.sample_path.store(true, Ordering::Relaxed);
        let in_flight = self.in_flight_bytes.load(Ordering::Relaxed).max(0) as u64;

        OperationProgress {
            phase,
            copy_workers,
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

/// O fechamento do canal acorda a thread sem esperar o próximo intervalo.
/// A queda do guard garante que nenhuma atualização atrase o resultado final.
pub(crate) struct PeriodicReporter {
    stop: Option<mpsc::Sender<()>>,
    handle: Option<JoinHandle<()>>,
}

impl PeriodicReporter {
    pub(crate) fn start(name: &str, seconds: u64, publish: impl Fn() + Send + 'static) -> Self {
        let interval = Duration::from_secs(seconds.clamp(1, 2));
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(interval) {
                    publish();
                }
            })
            .ok();
        Self {
            stop: Some(tx),
            handle,
        }
    }
}

impl Drop for PeriodicReporter {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub struct OperationReporter {
    metrics: Arc<OperationMetrics>,
    callback: Option<ProgressCallback>,
    publish_lock: Arc<Mutex<()>>,
    timer: Option<PeriodicReporter>,
}

impl OperationReporter {
    pub fn start(
        metrics: Arc<OperationMetrics>,
        callback: Option<ProgressCallback>,
        interval_seconds: u64,
    ) -> Self {
        let mut reporter = Self {
            metrics: Arc::clone(&metrics),
            callback: callback.clone(),
            publish_lock: Arc::new(Mutex::new(())),
            timer: None,
        };
        reporter.publish();
        if let Some(cb) = callback {
            let lock = Arc::clone(&reporter.publish_lock);
            reporter.timer = Some(PeriodicReporter::start(
                "gt-op-reporter",
                interval_seconds,
                move || {
                    let _guard = lock.lock().unwrap();
                    cb(metrics.snapshot());
                },
            ));
        }
        reporter
    }

    pub fn publish(&self) -> OperationProgress {
        let _guard = self.publish_lock.lock().unwrap();
        let snap = self.metrics.snapshot();
        if let Some(ref cb) = self.callback {
            cb(snap.clone());
        }
        snap
    }

    pub fn stop(&mut self) {
        self.timer = None;
    }
}

/// Shared cooperative cancellation flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn records_one_copy_path_per_snapshot_and_phase() {
        let metrics = OperationMetrics::new();
        metrics.current_path(Path::new("first"));
        metrics.current_path(Path::new("second"));
        assert_eq!(metrics.snapshot().current_file, "first");
        metrics.current_path(Path::new("third"));
        assert_eq!(metrics.snapshot().current_file, "third");
        metrics.current_path(Path::new("scanning"));
        metrics.set_phase(OperationPhase::Copying);
        metrics.current_path(Path::new("copying"));
        assert_eq!(metrics.snapshot().current_file, "copying");
    }
}
