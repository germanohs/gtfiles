//! Página e painel das operações de arquivo.
mod history;
pub(in crate::gui) use history::HistoryView;

use kit_rune::prelude::*;
use kit_rune::rune::ScrollSpec;
use kit_rune::rune_kit::{ButtonVariant, ControlSize, Progress, ScrollBar, StateColors};
use kit_rune::shell::Page;

use crate::app::state::{OperationKind, OperationTask};
use crate::core::models::{
    fmt_eta, fmt_rate, format_decimal, format_elapsed_precise, format_integer, format_size,
};
use crate::core::operation_progress::{OperationPhase, OperationProgress};
use crate::gui::app::GtApp;
use crate::gui::controls::tool;
use crate::gui::icons;
use crate::gui::modals::Modal;

impl GtApp {
    pub(in crate::gui) fn operations_page(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> Page {
        Page::new(t!("Operações", "Operations"))
            .fixed()
            .child(self.operations_header(k, width))
            .child(if self.history_view.visible {
                self.history_content(k, width, layer)
            } else {
                self.operations_list(k)
            })
    }

    pub(in crate::gui) fn clear_session_button(&self, k: &Kit) -> Option<El> {
        self.ctrl
            .state
            .operations
            .iter()
            .any(|task| !task.is_running)
            .then(|| {
                Button::new(t!("Limpar concluídas", "Clear completed"))
                    .icon(&icons::BROOM)
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut GtApp| s.ctrl.state.clear_finished_operations())
                    .build(k)
                    .key("clear-operations")
                    .help(t!(
                        "Remove desta sessão e mantém o histórico salvo.",
                        "Remove from this session and keep saved history."
                    ))
                    .keyboard_focus_only()
            })
    }

    /// A lista de operações, que também aparece no painel embaixo do explorador. Ocupa a altura
    /// que recebe e rola por dentro.
    pub(in crate::gui) fn operations_list(&self, k: &Kit) -> El {
        let ops = &self.ctrl.state.operations;
        // A rolagem corta o que passa da borda: a folga é para as sombras e o anel do foco.
        let list = col().key("operations").px(16.0).pt(4.0).pb(16.0).gap(8.0);
        let list = if ops.is_empty() {
            list.child(
                empty(
                    k,
                    &icons::STACK,
                    t!("Nenhuma operação ainda", "No operations yet"),
                    t!(
                        "Acompanhe cópias, movimentações, exclusões, permissões e tarefas do 7-Zip.",
                        "Follow copies, moves, deletions, permission changes and 7-Zip tasks."
                    ),
                )
                .w_full()
                .padding(8.0),
            )
        } else {
            let group = |running, issues| {
                ops.iter()
                    .rev()
                    .filter(move |task| {
                        task.is_running == running && (running || (task.error_count > 0) == issues)
                    })
                    .map(|task| operation_card(k, task))
            };
            list.children(group(true, false))
                .children(group(false, true))
                .children(group(false, false))
        };
        list.scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
        .mx(-16.0)
        .mt(-4.0)
        .grow(1.0)
        .min_h(0.0)
    }

    /// As primeiras mensagens de erro da operação, em um diálogo.
    fn show_operation_errors(&mut self, id: u64) {
        let Some(task) = self.ctrl.state.operations.iter().find(|t| t.id == id) else {
            return;
        };
        let mut body = task.error_samples.join("\n");
        if task.error_count > task.error_samples.len() {
            body.push_str(&tf!(
                "\n… e mais {}",
                "\n… and {} more",
                task.error_count - task.error_samples.len()
            ));
        }
        self.modal = Some(Modal::Message {
            title: tf!("Ocorrências — {}", "Issues — {}", task.summary),
            body,
            error: true,
        });
    }
}

fn operation_card(k: &Kit, task: &OperationTask) -> El {
    let bar_color = if task.is_running {
        k.c.text_accent
    } else if task.error_count > 0 {
        k.c.warning.fg
    } else if task.cancelled {
        k.c.text_muted
    } else {
        k.c.success.fg
    };
    let progress = Progress::new(progress_fraction(task))
        .color(bar_color)
        .build(k)
        .label(task.summary.as_str());
    let details = match &task.progress {
        Some(progress) => Some(progress_details(k, task, progress)),
        None => task.simple_percent.map(|pct| {
            row().w_full().child(
                text(format!("{pct}%"))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
        }),
    };
    panel(k)
        .key(format!("op-{}", task.id))
        .role("group")
        .label(task.summary.as_str())
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .child(operation_header(k, task))
        .child(progress)
        .children(details)
        .children(current_file(k, task))
        .children((task.error_count > 0).then(|| error_row(k, task)))
}

/// Ícone, resumo e fase à esquerda; cancelar ou resultado à direita.
fn operation_header(k: &Kit, task: &OperationTask) -> El {
    let id = task.id;
    let (glyph, color) = match task.kind {
        OperationKind::Copy | OperationKind::RootCopy => (&icon::COPY, k.c.text_accent),
        OperationKind::Move | OperationKind::RootMove => {
            (&icons::ARROW_SQUARE_OUT, k.c.text_accent)
        }
        OperationKind::Delete | OperationKind::RootDelete => (&icon::TRASH, k.c.danger.icon),
        OperationKind::Permissions => (&icon::LOCK, k.c.text_accent),
        OperationKind::ArchiveCompress => (&icons::ARCHIVE, k.c.warning.icon),
        OperationKind::ArchiveExtract => (&icons::PACKAGE, k.c.warning.icon),
    };
    let phase = phase_text(task);
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(task.summary.as_str())
                .font(k.ty.ui_medium)
                .truncate()
                .w_full(),
        )
        .children(
            (!phase.is_empty()).then(|| text(phase).font(k.ty.small).color(k.c.text_muted).wrap()),
        );
    let head = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(icon(glyph, 20.0).color(color).shrink())
        .child(names);
    if task.is_running {
        let cancelling = task.is_cancelling();
        return head.children(task.cancel.is_some().then(|| {
            tool(
                &icon::STOP,
                if cancelling {
                    t!("Cancelando…", "Canceling…")
                } else {
                    t!("Cancelar", "Cancel")
                },
            )
            .disabled(cancelling)
            .on_press(move |s: &mut GtApp| s.ctrl.cancel_operation(id))
            .build(k)
            .key(format!("cancel-{id}"))
            .keyboard_focus_only()
        }));
    }
    let (state, label) = if task.error_count > 0 {
        (k.c.warning, t!("Com ocorrências", "With issues"))
    } else if task.cancelled {
        let neutral = StateColors {
            bg: k.c.layer_02,
            fg: k.c.text_muted,
            ..k.c.info
        };
        (neutral, t!("Cancelada", "Canceled"))
    } else {
        (k.c.success, t!("Concluída", "Completed"))
    };
    head.child(status(k, state, label).shrink()).child(
        tool(&icon::X, t!("Remover da lista", "Remove from list"))
            .on_press(move |s: &mut GtApp| {
                s.ctrl.state.remove_operation(id);
            })
            .build(k)
            .key(format!("dismiss-{id}"))
            .keyboard_focus_only(),
    )
}

fn phase_text(task: &OperationTask) -> String {
    if task.is_cancelling() {
        return t!("Cancelando…", "Canceling…").into();
    }
    let progress = match &task.progress {
        Some(progress) if task.is_running => progress,
        None if task.is_running && task.status_text.is_empty() => {
            return t!("Iniciando…", "Starting…").into();
        }
        _ => return task.status_text.clone(),
    };
    match progress.phase {
        OperationPhase::Scanning if task.kind == OperationKind::Permissions => {
            t!("Lendo permissões…", "Reading permissions…").into()
        }
        OperationPhase::ChangingPermissions => {
            t!("Alterando permissões…", "Changing permissions…").into()
        }
        OperationPhase::Scanning => {
            if progress.total_directories > 0 {
                tf!(
                    "Inventariando… {} arquivos · {} pastas · {}",
                    "Taking inventory… {} files · {} folders · {}",
                    format_integer(progress.total_files),
                    format_integer(progress.total_directories),
                    format_size(progress.total_bytes)
                )
            } else {
                tf!(
                    "Inventariando… {} arquivos · {}",
                    "Taking inventory… {} files · {}",
                    format_integer(progress.total_files),
                    format_size(progress.total_bytes)
                )
            }
        }
        OperationPhase::Preparing => {
            if progress.total_directories > 0 {
                tf!(
                    "Preparando destino… {} / {} pastas",
                    "Preparing destination… {} / {} folders",
                    format_integer(progress.completed_directories),
                    format_integer(progress.total_directories)
                )
            } else {
                t!("Preparando destino…", "Preparing destination…").into()
            }
        }
        OperationPhase::Syncing if task.kind == OperationKind::Move => t!(
            "Movendo: sincronizando gravação no disco…",
            "Moving: syncing writes to disk…"
        )
        .into(),
        OperationPhase::Syncing => t!(
            "Sincronizando gravação no disco…",
            "Syncing writes to disk…"
        )
        .into(),
        OperationPhase::Copying if progress.is_finishing_write() => {
            t!("Finalizando a gravação…", "Finishing writes…").into()
        }
        OperationPhase::Copying if task.kind == OperationKind::Move => t!(
            "Movendo entre discos: copiando com segurança",
            "Moving across disks: copying safely"
        )
        .into(),
        OperationPhase::Deleting if task.kind == OperationKind::Move => t!(
            "Movendo: removendo as origens já copiadas",
            "Moving: removing the sources already copied"
        )
        .into(),
        OperationPhase::Copying => t!("Copiando", "Copying").into(),
        OperationPhase::Deleting => t!("Excluindo", "Deleting").into(),
        _ => task.status_text.clone(),
    }
}

fn progress_fraction(task: &OperationTask) -> Option<f32> {
    if !task.is_running {
        if !task.cancelled && task.error_count == 0 {
            return Some(1.0);
        }
        return task
            .progress
            .as_ref()
            .map(|p| (p.percent() / 100.0) as f32)
            .or_else(|| task.simple_percent.map(|pct| f32::from(pct) / 100.0))
            .or(Some(0.0));
    }
    match &task.progress {
        Some(progress) => (!task.is_indeterminate()).then(|| (progress.percent() / 100.0) as f32),
        None => task
            .simple_percent
            .filter(|percent| *percent > 0)
            .map(|percent| f32::from(percent) / 100.0),
    }
}

fn eta_for(progress: &OperationProgress) -> String {
    let left_bytes = progress
        .total_bytes
        .saturating_sub(progress.progress_bytes());
    if left_bytes > 0 && progress.bytes_per_second >= 1.0 {
        return fmt_eta(left_bytes, progress.bytes_per_second);
    }
    let left_files = progress
        .total_files
        .saturating_sub(progress.completed_files);
    if left_files > 0 && progress.files_per_second >= 0.1 {
        return fmt_eta(left_files, progress.files_per_second);
    }
    "—".into()
}

/// Volume, velocidade, tempo restante e threads.
fn progress_details(k: &Kit, task: &OperationTask, progress: &OperationProgress) -> El {
    let detail = |label: String| text(label).font(k.ty.small).color(k.c.text_muted);
    let profile = &task.profile;
    if task.kind == OperationKind::Permissions {
        let count = |done, total| format!("{}/{}", format_integer(done), format_integer(total));
        let limit = if progress.phase == OperationPhase::Scanning {
            profile.scanners
        } else {
            profile.workers
        };
        let mut row_el = row().w_full().gaps(4.0, 12.0).flex_wrap();
        if progress.phase != OperationPhase::Scanning {
            row_el = row_el.child(detail(format!(
                "{}%",
                format_decimal(progress.percent(), 1)
            )));
        }
        return row_el
            .child(detail(tf!(
                "{} arquivos",
                "{} files",
                count(progress.completed_files, progress.total_files)
            )))
            .child(detail(tf!(
                "{} pastas",
                "{} folders",
                count(progress.completed_directories, progress.total_directories)
            )))
            .child(detail(format_elapsed_precise(progress.elapsed)))
            .child(detail(tf!("Até {} threads", "Up to {} threads", limit)));
    }
    let threads = match progress.copy_workers {
        Some(workers) => detail(tf!(
            "Cópia · {} de {} workers",
            "Copy · {} of {} workers",
            workers,
            profile.workers
        ))
        .help(tf!(
            "Executores ativos na fila de cópia (ajustados à topologia do disco e ao tamanho dos arquivos). A varredura usa até {} threads.",
            "Active workers in the copy queue (tuned to drive topology and file sizes). Scanning uses up to {} threads.",
            profile.scanners
        )),
        None => detail(tf!(
            "Até {}/{} threads",
            "Up to {}/{} threads",
            profile.scanners,
            profile.workers
        )),
    };

    // Durante o inventário e a preparação ainda não há transferência de bytes nem taxa/ETA real.
    if task.is_running && progress.phase == OperationPhase::Scanning {
        return row()
            .w_full()
            .gaps(4.0, 12.0)
            .flex_wrap()
            .child(detail(format_elapsed_precise(progress.elapsed)))
            .child(threads);
    }
    if task.is_running && progress.phase == OperationPhase::Preparing {
        let mut prep = row().w_full().gaps(4.0, 12.0).flex_wrap().child(detail(tf!(
            "{} arquivos",
            "{} files",
            format_integer(progress.total_files)
        )));
        if progress.total_bytes > 0 {
            prep = prep.child(detail(format_size(progress.total_bytes)));
        }
        return prep
            .child(detail(format_elapsed_precise(progress.elapsed)))
            .child(threads);
    }

    let mut details = row()
        .w_full()
        .gaps(4.0, 12.0)
        .flex_wrap()
        .child(detail(format!(
            "{}%",
            format_decimal(progress.percent(), 1)
        )));
    if progress.total_files > 0 || progress.total_directories == 0 {
        details = details.child(detail(tf!(
            "{} / {} arquivos",
            "{} / {} files",
            format_integer(progress.completed_files),
            format_integer(progress.total_files)
        )));
    } else {
        details = details.child(detail(tf!(
            "{} / {} pastas",
            "{} / {} folders",
            format_integer(progress.completed_directories),
            format_integer(progress.total_directories)
        )));
    }
    if progress.total_bytes > 0 {
        details = details.child(detail(format!(
            "{} / {}",
            format_size(progress.progress_bytes()),
            format_size(progress.total_bytes)
        )));
    }
    if task.is_running
        && !progress.is_finishing_write()
        && progress.phase != OperationPhase::Syncing
    {
        if progress.total_bytes > 0 {
            details = details.child(detail(fmt_rate(progress.bytes_per_second)));
        }
        details = details
            .child(detail(tf!(
                "{} arq/s",
                "{} files/s",
                format_integer(progress.files_per_second.round() as u64)
            )))
            .child(detail(format!("ETA {}", eta_for(progress))));
    } else if !task.is_running {
        if progress.completed_bytes > 0 && progress.bytes_per_second >= 1.0 {
            details = details.child(detail(fmt_rate(progress.bytes_per_second)));
        }
        if progress.completed_files > 0 && progress.files_per_second >= 1.0 {
            details = details.child(detail(tf!(
                "{} arq/s",
                "{} files/s",
                format_integer(progress.files_per_second.round() as u64)
            )));
        }
    }
    details
        .child(detail(format_elapsed_precise(progress.elapsed)))
        .child(threads)
}

fn current_file(k: &Kit, task: &OperationTask) -> Option<El> {
    if !task.is_running || task.is_cancelling() {
        return None;
    }
    let progress = task.progress.as_ref()?;
    if progress.phase == OperationPhase::Syncing || progress.current_file.is_empty() {
        return None;
    }
    Some(
        text(progress.current_file.as_str())
            .font(k.ty.small)
            .color(k.c.text_muted)
            .truncate()
            .w_full(),
    )
}

fn error_row(k: &Kit, task: &OperationTask) -> El {
    let id = task.id;
    let details = (!task.error_samples.is_empty()).then(|| {
        Button::new(t!("Ver detalhes…", "View details…"))
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut GtApp| s.show_operation_errors(id))
            .build(k)
            .key(format!("errors-{id}"))
            .keyboard_focus_only()
    });
    row()
        .w_full()
        .gaps(4.0, 8.0)
        .flex_wrap()
        .items_center()
        .child(
            text(tf!(
                "{} ocorrência(s)",
                "{} issue(s)",
                format_integer(task.error_count as u64)
            ))
            .color(k.c.warning.fg),
        )
        .children(details)
}

#[cfg(test)]
mod tests;
