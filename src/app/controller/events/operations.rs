//! Fim das operações de arquivos.
use jiff::Timestamp;

use super::EventOutcome;
use crate::app::controller::ExplorerController;
use crate::app::state::{OperationKind, OperationTask, TransferChange, TransferConflict};
use crate::core::models::{
    fmt_eta, fmt_rate, format_decimal, format_elapsed_precise, format_integer, format_size,
};
use crate::core::operation_progress::{OperationPhase, OperationProgress, OperationResult};

/// Resumo ao vivo exibido na barra de status enquanto a operação está ativa.
pub(super) fn running_status(kind: OperationKind, progress: &OperationProgress) -> String {
    match progress.phase {
        OperationPhase::Scanning if kind == OperationKind::Permissions => {
            t!("Lendo permissões…", "Reading permissions…").to_string()
        }
        OperationPhase::Scanning => tf!(
            "Inventariando… {} arquivos · {}",
            "Taking inventory… {} files · {}",
            format_integer(progress.total_files),
            format_size(progress.total_bytes)
        ),
        OperationPhase::Preparing => {
            if progress.total_directories > 0 {
                tf!(
                    "Preparando destino… {} / {} pastas",
                    "Preparing destination… {} / {} folders",
                    format_integer(progress.completed_directories),
                    format_integer(progress.total_directories)
                )
            } else {
                t!("Preparando destino…", "Preparing destination…").to_string()
            }
        }
        OperationPhase::Syncing => t!(
            "Sincronizando gravação no disco…",
            "Syncing writes to disk…"
        )
        .to_string(),
        OperationPhase::ChangingPermissions => tf!(
            "Alterando permissões: {}%",
            "Changing permissions: {}%",
            format_decimal(progress.percent(), 1)
        ),
        OperationPhase::Copying | OperationPhase::Deleting => {
            let verb = if progress.is_finishing_write() {
                t!("Finalizando gravação", "Finishing writes")
            } else if kind == OperationKind::Move && progress.phase == OperationPhase::Deleting {
                t!("Movendo (removendo origens)", "Moving (removing sources)")
            } else if kind == OperationKind::Move {
                t!("Movendo", "Moving")
            } else if progress.phase == OperationPhase::Deleting {
                t!("Excluindo", "Deleting")
            } else {
                t!("Copiando", "Copying")
            };
            let pct = format_decimal(progress.percent(), 1);
            if progress.is_finishing_write() {
                return format!("{verb}: {pct}%");
            }
            let rate = if progress.total_bytes > 0 && progress.bytes_per_second >= 1.0 {
                Some(fmt_rate(progress.bytes_per_second))
            } else if progress.files_per_second >= 1.0 {
                Some(tf!(
                    "{} arq/s",
                    "{} files/s",
                    format_integer(progress.files_per_second.round() as u64)
                ))
            } else {
                None
            };
            let left_bytes = progress
                .total_bytes
                .saturating_sub(progress.progress_bytes());
            let left_files = progress
                .total_files
                .saturating_sub(progress.completed_files);
            let eta = if left_bytes > 0 && progress.bytes_per_second >= 1.0 {
                fmt_eta(left_bytes, progress.bytes_per_second)
            } else if left_files > 0 && progress.files_per_second >= 0.1 {
                fmt_eta(left_files, progress.files_per_second)
            } else {
                "—".to_string()
            };
            match rate {
                Some(rate) if eta != "—" => format!("{verb}: {pct}% · {rate} · ETA {eta}"),
                Some(rate) => format!("{verb}: {pct}% · {rate}"),
                None => format!("{verb}: {pct}%"),
            }
        }
        OperationPhase::Completed | OperationPhase::Cancelled => String::new(),
    }
}

impl ExplorerController {
    fn finish_operation(
        &mut self,
        id: u64,
        out: &mut EventOutcome,
        refresh: bool,
    ) -> Option<&mut OperationTask> {
        out.operations_finished.push(id);
        out.reload_directory |= refresh;
        let task = self.state.operation_mut(id)?;
        task.is_running = false;
        task.cancel = None;
        task.finished_at = Some(Timestamp::now());
        Some(task)
    }

    pub(super) fn finish_external(
        &mut self,
        id: u64,
        status: String,
        error: Option<(String, String)>,
        refresh: bool,
        out: &mut EventOutcome,
    ) {
        if let Some(task) = self.finish_operation(id, out, refresh) {
            task.status_text.clone_from(&status);
            if let Some((_, message)) = &error {
                task.error_count = 1;
                task.error_samples.push(message.clone());
            } else if !task.cancelled
                && matches!(
                    task.kind,
                    OperationKind::ArchiveCompress | OperationKind::ArchiveExtract
                )
            {
                task.simple_percent = Some(100);
            }
        }
        if error.is_some() {
            out.dialog_error = error;
        }
        self.state.status = status;
    }

    /// A verificação não iniciou uma cópia. Não deixe uma tarefa fantasma nem mostre um aviso de
    /// sucesso por uma ação ainda não confirmada.
    pub(super) fn transfer_blocked(
        &mut self,
        id: u64,
        reason: Result<TransferConflict, String>,
        out: &mut EventOutcome,
    ) {
        let Some(index) = self.state.operations.iter().position(|t| t.id == id) else {
            return;
        };
        let task = self.state.operations.remove(index);
        if task.is_cancelling() || self.state.close_after_cancel {
            self.state.status = t!("Operação cancelada.", "Operation canceled.").into();
            return;
        }
        match reason {
            Ok(conflict) => {
                self.state.status =
                    t!("Há itens com o mesmo nome.", "Some names already exist.").into();
                out.conflicts.push(conflict);
            }
            Err(error) => {
                self.state.status.clone_from(&error);
                out.toast_notice = Some((error, true));
            }
        }
    }

    pub(super) fn operation_finished(
        &mut self,
        id: u64,
        result: OperationResult,
        change: Option<TransferChange>,
        out: &mut EventOutcome,
    ) {
        if let Some(change) = change {
            out.transfers.push(change);
        }
        if let Some(task) = self.finish_operation(id, out, true) {
            task.error_count =
                result.final_progress.errors.max(result.errors.len() as u64) as usize;
            task.error_samples = result.errors.into_iter().take(200).collect();
            task.cancelled = result.final_progress.phase == OperationPhase::Cancelled;
            let (mut label, mut status) = finished_labels(&result.final_progress, task.error_count);
            if task.kind == OperationKind::Permissions {
                label = if result.processed == 1 {
                    tf!("{label} · 1 item processado", "{label} · 1 item processed")
                } else {
                    tf!(
                        "{label} · {} itens processados",
                        "{label} · {} items processed",
                        format_integer(result.processed)
                    )
                };
                status = format!("{} — {label}", task.summary);
            }
            task.status_text = label;
            task.progress = Some(result.final_progress);
            self.state.status = status;
        }
    }
}

/// O que o painel de operações e a barra de status dizem ao fim de uma operação.
fn finished_labels(progress: &OperationProgress, errors: usize) -> (String, String) {
    let label = match progress.phase {
        OperationPhase::Cancelled => t!("Cancelada", "Canceled").to_string(),
        _ if errors > 0 => {
            tf!(
                "Concluída com {} erro(s)",
                "Completed with {} error(s)",
                format_integer(errors as u64)
            )
        }
        _ => t!("Concluída", "Completed").to_string(),
    };
    let status = match progress.phase {
        OperationPhase::Cancelled => t!("Operação cancelada.", "Operation canceled.").to_string(),
        _ if errors > 0 => tf!(
            "Concluído com {} erro(s) ({} arquivos).",
            "Completed with {} error(s) ({} files).",
            format_integer(errors as u64),
            format_integer(progress.completed_files)
        ),
        _ => tf!(
            "Operação concluída: {} arquivos · {} em {}.",
            "Operation completed: {} files · {} in {}.",
            format_integer(progress.completed_files),
            crate::core::models::format_size(progress.completed_bytes),
            format_elapsed_precise(progress.elapsed)
        ),
    };
    (label, status)
}
