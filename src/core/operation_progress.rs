//! Progresso, cancelamento e resultado das operações de arquivo.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Cadência de publicação visual para o painel de operações: mantém barra, contagem, arquivo
/// atual e cronômetro vivos mesmo em cópias rápidas em NVMe (200 ms = 5 atualizações/s), enquanto
/// a janela configurável de 1 s / 2 s suaviza a velocidade (MB/s, arq/s) e o ETA.
const UI_PROGRESS_TICK: Duration = Duration::from_millis(200);
/// Intervalo mínimo entre duas amostras registradas na janela deslizante de velocidade.
const MIN_RATE_SAMPLE_GAP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OperationPhase {
    #[default]
    Scanning,
    Preparing,
    Copying,
    Syncing,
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
        matches!(
            self.phase,
            OperationPhase::Scanning | OperationPhase::Preparing
        )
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
        if self.phase == OperationPhase::Syncing {
            return 99.9;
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
    execution_start_bytes: u64,
    execution_start_files: u64,
    rate_window: Duration,
    /// Amostras `(instante, io_bytes, completed_files)` na janela deslizante de velocidade.
    samples: VecDeque<(Instant, u64, u64)>,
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
        Self::with_started(Instant::now())
    }

    pub fn with_started(started: Instant) -> Self {
        let now = Instant::now();
        Self {
            started,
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
                execution_start_bytes: 0,
                execution_start_files: 0,
                rate_window: Duration::from_secs(1),
                samples: VecDeque::with_capacity(16),
            }),
        }
    }

    pub fn set_rate_window(&self, window: Duration) {
        self.sampling.lock().unwrap().rate_window = window.max(Duration::from_millis(250));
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
            let io_bytes = self.io_bytes.load(Ordering::Relaxed);
            let completed_files = self.completed_files.load(Ordering::Relaxed);
            st.executing = true;
            st.execution_at = now;
            st.execution_start_bytes = io_bytes;
            st.execution_start_files = completed_files;
            st.samples.clear();
            st.samples.push_back((now, io_bytes, completed_files));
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
        let (byte_rate, file_rate) = if !st.executing || st.phase == OperationPhase::Syncing {
            (0.0, 0.0)
        } else if finished {
            let seconds = now.saturating_duration_since(st.execution_at).as_secs_f64();
            if seconds > 0.0 {
                let delta_bytes = io_bytes.saturating_sub(st.execution_start_bytes);
                let delta_files = completed_files.saturating_sub(st.execution_start_files);
                (delta_bytes as f64 / seconds, delta_files as f64 / seconds)
            } else {
                (0.0, 0.0)
            }
        } else {
            // Mantém amostras da janela configurada (1 s ou 2 s) para suavizar a velocidade
            // sem atrasar as atualizações visuais de 200 ms.
            let should_push = st.samples.back().is_none_or(|(last, _, _)| {
                now.saturating_duration_since(*last) >= MIN_RATE_SAMPLE_GAP
            });
            if should_push {
                st.samples.push_back((now, io_bytes, completed_files));
            }
            while st.samples.len() > 2
                && now.saturating_duration_since(st.samples[1].0) >= st.rate_window
            {
                st.samples.pop_front();
            }
            if let Some(&(base_at, base_bytes, base_files)) = st.samples.front() {
                let seconds = now.saturating_duration_since(base_at).as_secs_f64();
                if seconds > 0.0 {
                    let delta_bytes = io_bytes.saturating_sub(base_bytes);
                    let delta_files = completed_files.saturating_sub(base_files);
                    (delta_bytes as f64 / seconds, delta_files as f64 / seconds)
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            }
        };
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
        Self::start_interval(name, Duration::from_secs(seconds.clamp(1, 2)), publish)
    }

    pub(crate) fn start_interval(
        name: &str,
        interval: Duration,
        publish: impl Fn() + Send + 'static,
    ) -> Self {
        let interval = interval.max(Duration::from_millis(50));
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
        metrics.set_rate_window(Duration::from_secs(interval_seconds.clamp(1, 2)));
        let mut reporter = Self {
            metrics: Arc::clone(&metrics),
            callback: callback.clone(),
            publish_lock: Arc::new(Mutex::new(())),
            timer: None,
        };
        reporter.publish();
        if let Some(cb) = callback {
            let lock = Arc::clone(&reporter.publish_lock);
            reporter.timer = Some(PeriodicReporter::start_interval(
                "gt-op-reporter",
                UI_PROGRESS_TICK,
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

    #[test]
    fn sliding_window_smooths_rates_and_completed_uses_overall_average() {
        let metrics = OperationMetrics::new();
        metrics.set_rate_window(Duration::from_secs(1));
        metrics.found_file(10_000, "a");
        metrics.found_file(10_000, "b");
        metrics.set_phase(OperationPhase::Copying);
        let t0 = metrics.sampling.lock().unwrap().execution_at;

        metrics.written(2_000);
        let s1 = metrics.snapshot_at(t0 + Duration::from_millis(200));
        assert!((s1.bytes_per_second - 10_000.0).abs() < 1.0);

        // Uma pausa de 200 ms não zera a taxa porque a janela de 1 s ainda cobre o trecho anterior.
        let s2 = metrics.snapshot_at(t0 + Duration::from_millis(400));
        assert!((s2.bytes_per_second - 5_000.0).abs() < 1.0);

        // Após avançar além da janela de 1 s, o cálculo passa a refletir a nova taxa.
        metrics.written(18_000);
        metrics.complete_file(10_000, false);
        metrics.complete_file(10_000, false);
        let s3 = metrics.snapshot_at(t0 + Duration::from_millis(1_600));
        assert!(s3.bytes_per_second > 10_000.0);

        metrics.set_phase(OperationPhase::Completed);
        let done = metrics.snapshot_at(t0 + Duration::from_secs(2));
        assert_eq!(done.percent(), 100.0);
        assert!((done.bytes_per_second - 10_000.0).abs() < 1.0);
        assert!((done.files_per_second - 1.0).abs() < 0.01);
    }

    #[test]
    fn preparing_is_indeterminate_and_syncing_holds_just_below_100() {
        let mut p = OperationProgress {
            phase: OperationPhase::Preparing,
            total_files: 10,
            total_bytes: 1000,
            ..Default::default()
        };
        assert!(p.is_indeterminate());
        assert_eq!(p.percent(), 0.0);

        p.phase = OperationPhase::Syncing;
        p.completed_files = 10;
        p.completed_bytes = 1000;
        assert!(!p.is_indeterminate());
        assert_eq!(p.percent(), 99.9);
    }
}
