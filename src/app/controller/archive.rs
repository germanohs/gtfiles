//! Compactação e extração com o 7-Zip em segundo plano.
use std::path::PathBuf;

use super::ExplorerController;
use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::app::history::Kind;
use crate::app::state::{OperationKind, UiEvent};
use crate::core::models::folder_display_name;
use crate::core::operation_progress::CancelToken;

impl ExplorerController {
    pub fn start_archive(
        &mut self,
        action: ArchiveAction,
        paths: Vec<PathBuf>,
        options: CompressionOptions,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let (label, kind) = match action {
            ArchiveAction::Compress => (
                t!("Compactando com 7-Zip", "Compressing with 7-Zip"),
                OperationKind::ArchiveCompress,
            ),
            ArchiveAction::ExtractHere => (
                t!("Extraindo aqui com 7-Zip", "Extracting here with 7-Zip"),
                OperationKind::ArchiveExtract,
            ),
            ArchiveAction::ExtractToFolder => (
                t!(
                    "Extraindo para pasta com 7-Zip",
                    "Extracting to folder with 7-Zip"
                ),
                OperationKind::ArchiveExtract,
            ),
        };
        let cancel = CancelToken::new();
        let summary = if paths.len() == 1 {
            format!("{label}: {}", folder_display_name(&paths[0]))
        } else {
            tf!("{label}: {} itens", "{label}: {} items", paths.len())
        };
        self.state.status = format!("{label}…");
        let ticket = self.history_ticket(if action == ArchiveAction::Compress {
            Kind::Compress
        } else {
            Kind::Extract
        });
        self.push_task(kind, summary, Some(cancel.clone()), move |id, tx, _| {
            let on_percent = move |percent| {
                let _ = tx.send(UiEvent::ArchiveProgress {
                    id,
                    percent,
                    label: format!("{label} ({percent}%)"),
                });
            };
            let (event, target) = run_archive(id, action, &paths, &options, &cancel, on_percent);
            if let Some(ticket) = ticket
                && let UiEvent::ArchiveFinished {
                    cancelled,
                    dialog_error,
                    ..
                } = &event
            {
                ticket.finish_simple(paths, target, dialog_error.as_deref(), *cancelled);
            }
            event
        })
        .map(|(id, _)| id)
    }
}

/// Executa o 7-Zip até o fim.
fn run_archive(
    id: u64,
    action: ArchiveAction,
    paths: &[PathBuf],
    options: &CompressionOptions,
    cancel: &CancelToken,
    on_percent: impl FnMut(u8),
) -> (UiEvent, Option<PathBuf>) {
    let finished = |status: String, dialog_error: Option<String>| UiEvent::ArchiveFinished {
        id,
        status,
        cancelled: false,
        dialog_error,
    };
    let prepared = match action {
        ArchiveAction::Compress => SevenZipIntegration::prepare_compression(paths, None, options),
        ArchiveAction::ExtractHere | ArchiveAction::ExtractToFolder => {
            SevenZipIntegration::prepare_extraction(
                &paths[0],
                action == ArchiveAction::ExtractToFolder,
                None,
                options.password.as_deref(),
            )
        }
    };
    let job = match prepared {
        Ok(job) => job,
        Err(err) => {
            return (
                finished(
                    tf!("Erro 7-Zip: {err}", "7-Zip error: {err}"),
                    Some(err.to_string()),
                ),
                None,
            );
        }
    };
    let result = job.run(cancel, Some(on_percent));
    // Cancelado (255) ou erro fatal (2+): o arquivo novo ficaria incompleto. O
    // destino não existia antes (nome livre ou recusado em `prepare_compression`).
    if action == ArchiveAction::Compress && matches!(result, Ok(code) if code >= 2) {
        let _ = std::fs::remove_file(&job.destination);
    }
    let event = match result {
        Ok(0) => finished(
            tf!(
                "7-Zip concluído: {}",
                "7-Zip finished: {}",
                job.destination.display()
            ),
            None,
        ),
        Ok(255) => UiEvent::ArchiveFinished {
            id,
            status: t!("Operação 7-Zip cancelada.", "7-Zip operation canceled.").to_string(),
            cancelled: true,
            dialog_error: None,
        },
        Ok(code) => finished(
            tf!(
                "7-Zip terminou com código {code}.",
                "7-Zip exited with code {code}."
            ),
            Some(tf!(
                "O 7-Zip retornou o código de erro {code}.",
                "7-Zip returned error code {code}."
            )),
        ),
        Err(err) => finished(
            tf!(
                "Erro ao executar 7-Zip: {err}",
                "Error running 7-Zip: {err}"
            ),
            Some(err.to_string()),
        ),
    };
    (event, Some(job.destination.clone()))
}
