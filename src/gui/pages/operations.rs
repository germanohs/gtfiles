//! Página Operações e a lista mostrada também no painel do Explorador.
use eframe::egui::{self, RichText};

use crate::app::state::{OperationKind, OperationTask};
use crate::core::models::{
    fmt_eta, fmt_rate, format_decimal, format_elapsed_precise, format_integer, format_size,
};
use crate::core::operation_progress::{OperationPhase, OperationProgress};
use crate::fluent::{icon as I, *};
use crate::gui::app::GtApp;
use crate::gui::modals::Modal;

/// O que os botões da lista pediram, aplicado depois de desenhá-la.
enum Action {
    Clear,
    Cancel(u64),
    Dismiss(u64),
    ShowErrors { title: String, body: String },
}

impl GtApp {
    pub fn operations_page(&mut self, ui: &mut egui::Ui) {
        page(ui, t!("Operações", "Operations"), |ui| {
            self.operations_list(ui)
        });
    }

    /// Lista de operações (página Operações e painel inferior do Explorador).
    pub fn operations_list(&mut self, ui: &mut egui::Ui) {
        let ops = &self.ctrl.state.operations;
        if ops.is_empty() {
            ui.label(body(t!("Nenhuma operação ainda. Cópias, movimentações, exclusões e 7-Zip aparecem aqui com velocidade, ETA e threads.", "No operations yet. Copies, moves, deletions and 7-Zip show up here with speed, ETA and threads.")));
            return;
        }
        let mut action = None;
        if ops.iter().any(|t| !t.is_running) {
            ui.horizontal(|ui| {
                if button(
                    ui,
                    BtnKind::Standard,
                    Some(I::BROOM),
                    t!("Limpar concluídas", "Clear completed"),
                )
                .clicked()
                {
                    action = Some(Action::Clear);
                }
            });
            ui.add_space(SP_S);
        }
        ui.spacing_mut().item_spacing.y = SP_XS;
        for task in ops.iter().rev() {
            card(ui, |ui| {
                operation_header(ui, task, &mut action);
                ui.add_space(SP_S);
                progress_bar(ui, progress_fraction(task), ui.available_width());
                if let Some(progress) = &task.progress {
                    progress_details(ui, task, progress);
                }
                if task.error_count > 0 {
                    error_row(ui, task, &mut action);
                }
            });
        }
        match action {
            Some(Action::Clear) => self.ctrl.state.clear_finished_operations(),
            Some(Action::Cancel(id)) => self.ctrl.cancel_operation(id),
            Some(Action::Dismiss(id)) => {
                self.ctrl.state.remove_operation(id);
            }
            Some(Action::ShowErrors { title, body }) => {
                self.modal = Some(Modal::Message {
                    title,
                    body,
                    error: true,
                });
            }
            None => {}
        }
    }
}

/// Ícone, resumo e fase à esquerda; cancelar ou resultado à direita.
fn operation_header(ui: &mut egui::Ui, t: &OperationTask, action: &mut Option<Action>) {
    let p = pal();
    let (op_icon, color) = match t.kind {
        OperationKind::Copy | OperationKind::RootCopy => (icon::COPY, accent().text),
        OperationKind::Move | OperationKind::RootMove => (I::ARROW_SQUARE_OUT, accent().text),
        OperationKind::Delete | OperationKind::RootDelete => (icon::TRASH, p.critical),
        OperationKind::ArchiveCompress => (I::ARCHIVE, p.caution),
        OperationKind::ArchiveExtract => (I::PACKAGE, p.caution),
    };
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            ui.label(icon_text(op_icon, 20.0).color(color));
            ui.vertical(|ui| {
                ui.add(egui::Label::new(body_strong(&t.summary)).truncate());
                ui.label(caption(phase_text(t)));
            });
        },
        |ui| {
            if t.is_running {
                if t.cancel.is_some()
                    && icon_button(ui, icon::STOP, t!("Cancelar", "Cancel")).clicked()
                {
                    *action = Some(Action::Cancel(t.id));
                }
            } else {
                let (txt, c) = if t.error_count > 0 {
                    (t!("Com ocorrências", "With issues"), p.caution)
                } else if t.cancelled {
                    (t!("Cancelada", "Canceled"), p.text_secondary)
                } else {
                    (t!("Concluída", "Completed"), p.success)
                };
                if icon_button(ui, icon::X, t!("Remover da lista", "Remove from list")).clicked() {
                    *action = Some(Action::Dismiss(t.id));
                }
                tag(ui, txt, c);
            }
        },
    );
}

fn phase_text(t: &OperationTask) -> String {
    match (&t.progress, t.is_running) {
        (_, false) => t.status_text.clone(),
        (Some(pr), true) => match pr.phase {
            OperationPhase::Scanning => tf!(
                "Inventariando… {} arquivos · {}",
                "Taking inventory… {} files · {}",
                format_integer(pr.total_files),
                format_size(pr.total_bytes)
            ),
            OperationPhase::Preparing => {
                t!("Preparando destino…", "Preparing destination…").to_string()
            }
            OperationPhase::Copying if pr.is_finishing_write() => {
                t!("Finalizando a gravação…", "Finishing writes…").to_string()
            }
            OperationPhase::Copying if t.kind == OperationKind::Move => t!(
                "Movendo entre discos: copiando com segurança",
                "Moving across disks: copying safely"
            )
            .to_string(),
            OperationPhase::Deleting if t.kind == OperationKind::Move => t!(
                "Movendo: removendo as origens já copiadas",
                "Moving: removing the sources already copied"
            )
            .to_string(),
            OperationPhase::Copying => t!("Copiando", "Copying").to_string(),
            OperationPhase::Deleting => t!("Excluindo", "Deleting").to_string(),
            _ => t.status_text.clone(),
        },
        (None, true) => {
            if t.status_text.is_empty() {
                t!("Iniciando…", "Starting…").to_string()
            } else {
                t.status_text.clone()
            }
        }
    }
}

fn progress_fraction(t: &OperationTask) -> Option<f32> {
    if !t.is_running {
        return Some(1.0);
    }
    match &t.progress {
        Some(progress) => (!t.is_indeterminate()).then(|| (progress.percent() / 100.0) as f32),
        None => t
            .simple_percent
            .filter(|v| *v > 0)
            .map(|v| v as f32 / 100.0),
    }
}

/// Volume, velocidade, tempo restante e threads.
fn progress_details(ui: &mut egui::Ui, t: &OperationTask, pr: &OperationProgress) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = SP_M;
        ui.label(caption(format!("{}%", format_decimal(pr.percent(), 1))));
        ui.label(caption(tf!(
            "{} / {} arquivos",
            "{} / {} files",
            format_integer(pr.completed_files),
            format_integer(pr.total_files)
        )));
        if pr.total_bytes > 0 {
            ui.label(caption(format!(
                "{} / {}",
                format_size(pr.progress_bytes()),
                format_size(pr.total_bytes)
            )));
        }
        if t.is_running && !pr.is_finishing_write() {
            ui.label(caption(fmt_rate(pr.bytes_per_second)));
            ui.label(caption(tf!(
                "{} arq/s",
                "{} files/s",
                format_integer(pr.files_per_second as u64)
            )));
            ui.label(caption(format!(
                "ETA {}",
                fmt_eta(
                    pr.total_bytes.saturating_sub(pr.progress_bytes()),
                    pr.bytes_per_second
                )
            )));
        }
        ui.label(caption(format_elapsed_precise(pr.elapsed)));
        if let Some(workers) = pr.copy_workers {
            ui.label(caption(tf!(
                "Cópia · {} de {} workers",
                "Copy · {} of {} workers",
                workers,
                t.profile.workers
            )))
            .on_hover_text(tf!(
                "Cada worker copia um arquivo por vez. A varredura usa até {} threads.",
                "Each worker copies one file at a time. Scanning uses up to {} threads.",
                t.profile.scanners
            ));
        } else {
            ui.label(caption(tf!(
                "Até {}/{} threads",
                "Up to {}/{} threads",
                t.profile.scanners,
                t.profile.workers
            )));
        }
    });
    if t.is_running && !pr.current_file.is_empty() {
        ui.add(egui::Label::new(caption(&pr.current_file)).truncate());
    }
}

fn error_row(ui: &mut egui::Ui, t: &OperationTask, action: &mut Option<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tf!(
                "{} ocorrência(s)",
                "{} issue(s)",
                format_integer(t.error_count as u64)
            ))
            .color(pal().caution),
        );
        if !t.error_samples.is_empty()
            && button(
                ui,
                BtnKind::Subtle,
                None,
                t!("Ver detalhes…", "View details…"),
            )
            .clicked()
        {
            let mut body = t.error_samples.join("\n");
            if t.error_count > t.error_samples.len() {
                body.push_str(&tf!(
                    "\n… e mais {}",
                    "\n… and {} more",
                    t.error_count - t.error_samples.len()
                ));
            }
            *action = Some(Action::ShowErrors {
                title: tf!("Ocorrências — {}", "Issues — {}", t.summary),
                body,
            });
        }
    });
}
