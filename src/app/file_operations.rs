//! Coordenação das operações de arquivo e do progresso delas.
mod copy;
mod copy_schedule;
mod created;
mod delete;
mod moving;
mod permissions;
mod plan;
mod small_coupled;
mod small_pipeline;
mod validate;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use self::copy::copy_planned_file;
use self::created::CreatedRoots;
pub use self::permissions::{PermissionBits, PermissionChange, PermissionTarget};
use self::plan::OperationPlan;
pub use self::plan::PlannedFile;
pub use self::validate::capture_destination_file;
pub use crate::core::file_snapshot::CopyConflictMode;
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationProgress, OperationReporter,
    OperationResult, ProgressCallback,
};
use crate::core::parallel::IoJob;
use crate::core::paths::{normalize_lexical, validate_operation_paths};
use crate::core::settings::OperationProfile;

/// Máximo de mensagens de erro detalhadas mantidas em memória por operação.
const MAX_ERROR_MESSAGES: usize = 2_000;

/// Progresso e amostras de erro de uma etapa, compartilhados pelos leitores e executores.
struct OperationLog {
    metrics: Arc<OperationMetrics>,
    reporter: OperationReporter,
    errors: Mutex<Vec<String>>,
    created: CreatedRoots,
}

impl OperationLog {
    fn start(callback: Option<ProgressCallback>, interval: u64) -> Self {
        Self::start_at(callback, interval, std::time::Instant::now())
    }

    fn start_at(
        callback: Option<ProgressCallback>,
        interval: u64,
        started: std::time::Instant,
    ) -> Self {
        let metrics = Arc::new(OperationMetrics::with_started(started));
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

/// Mover exige a preservação dos metadados antes de autorizar a exclusão da origem.
enum Operation<'a> {
    Copy(&'a Path),
    Duplicate,
    Move(&'a Path, TransferNames),
    Delete,
    UndoCopy(jiff::Timestamp),
}

/// Uma busca recursiva pode selecionar itens de pastas diferentes.
#[derive(Clone, Copy)]
enum Destination<'a> {
    Folder(&'a Path),
    BesideSource,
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
            Operation::Copy(destination),
            &cancel,
            conflict_mode,
            cb,
        )
        .0
    }

    pub(crate) fn duplicate(
        &self,
        paths: &[PathBuf],
        cancel: CancelToken,
        callback: ProgressCallback,
    ) -> OperationResult {
        self.run(
            paths,
            Operation::Duplicate,
            &cancel,
            CopyConflictMode::Rename,
            Some(callback),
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
            Operation::Delete,
            &cancel,
            CopyConflictMode::Rename,
            cb,
        )
        .0
    }

    /// Desfazer só vale para uma cópia sem edições posteriores. A exclusão
    /// comum, escolhida explicitamente, continua com o seu próprio inventário.
    pub(crate) fn undo_copy(
        &self,
        paths: &[PathBuf],
        completed: jiff::Timestamp,
        cancel: CancelToken,
        progress: ProgressCallback,
    ) -> OperationResult {
        self.run(
            paths,
            Operation::UndoCopy(completed),
            &cancel,
            CopyConflictMode::Rename,
            Some(progress),
        )
        .0
    }

    /// A movimentação reutiliza o inventário da cópia. Os nomes ocupados por
    /// renomeações anteriores da mesma operação ficam reservados.
    fn run(
        &self,
        paths: &[PathBuf],
        operation: Operation<'_>,
        cancel: &CancelToken,
        conflict_mode: CopyConflictMode,
        callback: Option<ProgressCallback>,
    ) -> (OperationResult, Option<OperationPlan>) {
        let duplicate = matches!(operation, Operation::Duplicate);
        let keep_source = duplicate || matches!(operation, Operation::Copy(_));
        // Só a exclusão comum deixa os links no lugar.
        let links = !matches!(operation, Operation::Delete);
        let undo_since = match operation {
            Operation::UndoCopy(time) => Some(time),
            _ => None,
        };
        let (destination, names) = match operation {
            Operation::Copy(dest) => (Some(dest), TransferNames::default()),
            Operation::Move(dest, names) => (Some(dest), names),
            Operation::Duplicate | Operation::Delete | Operation::UndoCopy(_) => {
                (None, TransferNames::default())
            }
        };
        let job = IoJob::start();
        let profile = self.profile;
        let mut log = OperationLog::start(callback, profile.refresh_interval_seconds);
        if let Err(error) = validate_operation_paths(paths, destination) {
            return (log.reject(error, cancel), None);
        }
        let destination = destination.map(normalize_lexical);
        let target = if duplicate {
            Some(Destination::BesideSource)
        } else {
            destination.as_deref().map(Destination::Folder)
        };
        let mut plan = None;
        if !cancel.is_cancelled() {
            plan = OperationPlan::scan(
                paths,
                target,
                links,
                job.budget(profile.scanners),
                conflict_mode,
                names,
                &mut log,
                cancel,
            );
        }

        // Nenhuma escrita, nem mesmo temporária, antes do fim do inventário.
        if let Some(plan) = &mut plan {
            if let Some(since) = undo_since
                && !plan.can_undo_copy(since, job.budget(profile.scanners), &log, cancel)
            {
                return (log.finish(cancel), None);
            }
            log.phase(OperationPhase::Preparing);
            if !cancel.is_cancelled() {
                let workers = job.budget(profile.workers);
                let scanners = job.budget(profile.scanners);
                match target {
                    Some(dest) => {
                        {
                            plan.keep_source = keep_source;
                        }
                        self.execute_copy(plan, dest, scanners, workers, &log, cancel);
                    }
                    None => Self::delete_plan(plan, workers, &log, cancel),
                }
            }
        }
        (log.finish(cancel), plan)
    }
}
