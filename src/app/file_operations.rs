//! Coordenação das operações de arquivo, progresso e compatibilidade da API pública.
mod copy;
mod copy_schedule;
mod created;
mod delete;
mod moving;
mod plan;
mod validate;

pub use copy::copy_planned_file;
use plan::OperationPlan;
pub use plan::{PlannedDirectory, PlannedFile};
pub use validate::{capture_destination_file, validate_destination_path};

pub use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};
pub use crate::core::paths::{
    detect_paste_conflicts, is_filesystem_root, is_same_or_child, normalize_lexical,
    normalize_roots, unique_path,
};
use crate::core::settings::OperationProfile;
#[cfg(target_os = "linux")]
pub use crate::platform::elevation::{build_root_copy_args, build_root_delete_args};
pub use crate::platform::elevation::{
    elevation_label, run_root_copy, run_root_delete, run_root_move,
};
pub use crate::platform::fs_ops::{is_btrfs, safe_rename, same_path};

use crate::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationProgress, OperationReporter,
    OperationResult, ProgressCallback,
};
use crate::core::parallel::IoJob;
use crate::core::paths::validate_operation_paths;
use created::CreatedRoots;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Máximo de mensagens de erro detalhadas mantidas em memória por operação.
pub const MAX_ERROR_MESSAGES: usize = 2_000;

/// Progresso e amostras de erro de uma etapa, compartilhados pelos leitores e executores.
struct OperationLog {
    metrics: Arc<OperationMetrics>,
    reporter: OperationReporter,
    errors: Mutex<Vec<String>>,
    created: CreatedRoots,
}

impl OperationLog {
    fn start(callback: Option<ProgressCallback>, interval: u64) -> Self {
        let metrics = Arc::new(OperationMetrics::new());
        let reporter = OperationReporter::start(Arc::clone(&metrics), callback, interval);
        Self {
            metrics,
            reporter,
            errors: Mutex::default(),
            created: CreatedRoots::default(),
        }
    }

    fn record_error(&self, path: &Path, err: &io::Error) {
        self.created.reject(path);
        self.metrics.error();
        let mut errors = self.errors.lock().unwrap();
        if errors.len() < MAX_ERROR_MESSAGES {
            errors.push(format!("{}: {err}", path.display()));
        }
    }

    fn phase(&self, phase: OperationPhase) {
        self.metrics.set_phase(phase);
        self.reporter.publish();
    }

    fn reject(mut self, error: &str, cancel: &CancelToken) -> OperationResult {
        self.metrics.error();
        self.errors.get_mut().unwrap().push(error.to_owned());
        self.finish(cancel)
    }

    fn finish(mut self, cancel: &CancelToken) -> OperationResult {
        self.reporter.stop();
        let cancelled = cancel.is_cancelled();
        self.metrics.set_phase(if cancelled {
            OperationPhase::Cancelled
        } else {
            OperationPhase::Completed
        });
        let final_progress = self.reporter.publish();
        OperationResult {
            created: self.created.finish(cancelled),
            processed: final_progress.completed_files + final_progress.completed_directories,
            bytes: final_progress.completed_bytes,
            cancelled,
            errors: self.errors.into_inner().unwrap(),
            final_progress,
        }
    }
}

/// Inventário completo antes da primeira escrita ou exclusão. Os arquivos
/// só aparecem completos e as pastas vazias são removidas de baixo para cima.
pub struct FileOperationService {
    pub profile: OperationProfile,
    /// Em Linux, antecipa e sincroniza a gravação de arquivos grandes em discos locais.
    pub continuous_write: bool,
}

/// Nomes já usados pela operação e nomes de origem a recuperar ao desfazer.
#[derive(Default)]
struct TransferNames {
    reserved: HashSet<PathBuf>,
    originals: HashMap<PathBuf, OsString>,
}

impl TransferNames {
    fn target(&self, source: &Path, is_dir: bool, dest: &Path) -> io::Result<PathBuf> {
        let mut target = validate::target_path(source, is_dir, dest)?;
        if let Some(name) = self.originals.get(source) {
            target.set_file_name(name);
        }
        Ok(target)
    }
}

impl FileOperationService {
    fn buffered(scanners: usize, workers: usize, refresh_interval_seconds: u64) -> Self {
        Self {
            profile: OperationProfile {
                scanners,
                workers,
                refresh_interval_seconds,
            },
            continuous_write: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn copy<F>(
        paths: &[PathBuf],
        destination: &Path,
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        conflict_mode: CopyConflictMode,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        Self::buffered(scanners, workers, refresh_interval_seconds).copy_to(
            paths,
            destination,
            cancel,
            conflict_mode,
            on_progress,
        )
    }

    pub fn copy_to<F>(
        &self,
        paths: &[PathBuf],
        destination: &Path,
        cancel: CancelToken,
        conflict_mode: CopyConflictMode,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        self.run(
            paths,
            Some(destination),
            &cancel,
            conflict_mode,
            cb,
            TransferNames::default(),
        )
        .0
    }

    pub fn delete<F>(
        paths: &[PathBuf],
        scanners: usize,
        workers: usize,
        cancel: CancelToken,
        refresh_interval_seconds: u64,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        Self::buffered(scanners, workers, refresh_interval_seconds).delete_items(
            paths,
            cancel,
            on_progress,
        )
    }

    pub fn delete_items<F>(
        &self,
        paths: &[PathBuf],
        cancel: CancelToken,
        on_progress: Option<F>,
    ) -> OperationResult
    where
        F: Fn(OperationProgress) + Send + Sync + 'static,
    {
        let cb = on_progress.map(|f| Arc::new(f) as ProgressCallback);
        self.run(
            paths,
            None,
            &cancel,
            CopyConflictMode::Rename,
            cb,
            TransferNames::default(),
        )
        .0
    }

    /// A movimentação reutiliza o inventário da cópia. Os nomes ocupados por
    /// renomeações anteriores da mesma operação ficam reservados.
    fn run(
        &self,
        paths: &[PathBuf],
        destination: Option<&Path>,
        cancel: &CancelToken,
        conflict_mode: CopyConflictMode,
        callback: Option<ProgressCallback>,
        names: TransferNames,
    ) -> (OperationResult, Option<OperationPlan>) {
        let job = IoJob::start();
        let profile = self.profile;
        let mut log = OperationLog::start(callback, profile.refresh_interval_seconds);
        if let Err(error) = validate_operation_paths(paths, destination) {
            return (log.reject(error, cancel), None);
        }
        let destination = destination.map(normalize_lexical);
        let mut plan = None;
        if !cancel.is_cancelled() {
            plan = OperationPlan::scan(
                paths,
                destination.as_deref(),
                job.budget(profile.scanners),
                conflict_mode,
                names,
                &mut log,
                cancel,
            );
        }

        // Nenhuma escrita, nem mesmo temporária, antes do fim do inventário.
        if let Some(plan) = &mut plan {
            log.phase(OperationPhase::Preparing);
            if !cancel.is_cancelled() {
                let workers = job.budget(profile.workers);
                match destination {
                    Some(dest) => {
                        if let Err(err) = self.execute_copy(plan, &dest, workers, &log, cancel) {
                            log.record_error(&dest, &err);
                        }
                    }
                    None => Self::delete_plan(plan, workers, &log, cancel),
                }
            }
        }
        (log.finish(cancel), plan)
    }
}
