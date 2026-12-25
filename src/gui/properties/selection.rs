//! Conteúdo da janela para arquivos e pastas.
use eframe::egui::{self, Align, Layout, RichText};

use super::data::{FolderScan, Properties};
use super::{size_with_bytes, title_row};
use crate::app::folder_stats::{FolderScanState, FolderStatistics};
use crate::core::models::{
    count_label, format_datetime_full, format_elapsed_precise, format_integer,
};
use crate::core::operation_progress::CancelToken;
use crate::fluent::{self, icon as I};

/// `scan` só existe quando há pastas para somar.
pub(super) fn body(
    ui: &mut egui::Ui,
    props: &Properties,
    scan: Option<&FolderScan>,
    workers: usize,
    cancel: &CancelToken,
) {
    if let Some(warning) = &props.warning {
        fluent::info_bar(
            ui,
            fluent::Severity::Warning,
            t!("Totais parciais", "Partial totals"),
            warning,
            false,
        );
    }
    if let Some(it) = &props.item {
        let (icon, color) = fluent::item_icon(it);
        title_row(ui, icon, color, &it.name, &it.type_label());
    } else {
        ui.horizontal(|ui| {
            fluent::icon_badge(ui, I::STACK, fluent::accent().fill, 52.0);
            ui.label(
                RichText::new(tf!(
                    "{} itens selecionados",
                    "{} items selected",
                    props.count
                ))
                .font(fluent::semibold_font(16.0)),
            );
        });
    }
    ui.add_space(10.0);
    fluent::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        details(ui, props, scan);
    });
    if let Some(scan) = scan
        && scan.error().is_none()
    {
        ui.add_space(10.0);
        fluent::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            scan_progress(ui, scan.latest.as_ref(), workers, cancel);
        });
    }
}

fn details(ui: &mut egui::Ui, props: &Properties, scan: Option<&FolderScan>) {
    if let Some(it) = &props.item {
        fluent::kv_row(ui, t!("Local", "Location"), &it.location());
    }
    let (files, folders, bytes) = match scan.and_then(|scan| scan.latest.as_ref()) {
        Some(s) => (s.files, s.folders, s.bytes),
        None => (props.files, 0, props.bytes),
    };
    if let Some(error) = scan.and_then(FolderScan::error) {
        ui.colored_label(fluent::pal().caution, error);
    } else {
        fluent::kv_row(ui, t!("Tamanho", "Size"), &size_with_bytes(bytes));
        if scan.is_some() {
            let files = count_label(files, t!("arquivo", "file"), t!("arquivos", "files"));
            let folders = count_label(folders, t!("pasta", "folder"), t!("pastas", "folders"));
            fluent::kv_row(
                ui,
                t!("Conteúdo", "Contents"),
                &format!("{files} · {folders}"),
            );
        }
    }
    if let Some(it) = &props.item {
        fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
        fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
        fluent::kv_row(
            ui,
            t!("Acessado", "Accessed"),
            &format_datetime_full(it.accessed),
        );
        for (label, value) in &props.extra_props {
            fluent::kv_row(ui, label, value);
        }
        if let Some(t) = &props.symlink_target {
            fluent::kv_row(ui, t!("Aponta para", "Points to"), t);
        }
    }
}

/// Soma das subpastas em paralelo, com o botão para parar.
fn scan_progress(
    ui: &mut egui::Ui,
    stats: Option<&FolderStatistics>,
    workers: usize,
    cancel: &CancelToken,
) {
    let p = fluent::pal();
    let running = stats.is_none_or(|s| s.state == FolderScanState::Reading);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tf!(
                "{}  Cálculo paralelo",
                "{}  Parallel calculation",
                I::CPU
            ))
            .font(fluent::semibold_font(13.0)),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (txt, col) = match stats.map(|s| s.state) {
                Some(FolderScanState::Completed) => (t!("Concluído", "Completed"), p.success),
                Some(FolderScanState::Cancelled) => {
                    (t!("Cancelado (parcial)", "Canceled (partial)"), p.caution)
                }
                _ => (t!("Lendo…", "Reading…"), fluent::accent().fill),
            };
            fluent::tag(ui, txt, col);
        });
    });
    ui.add_space(4.0);
    let w = ui.available_width();
    fluent::progress_bar(ui, if running { None } else { Some(1.0) }, w);
    ui.add_space(6.0);
    if let Some(s) = stats {
        scan_rows(ui, s, workers);
        if running {
            ui.add(
                egui::Label::new(
                    RichText::new(&s.current_folder)
                        .size(11.0)
                        .color(p.text_tertiary),
                )
                .truncate(),
            );
        }
    }
    if running
        && fluent::button(
            ui,
            fluent::BtnKind::Standard,
            Some(I::STOP),
            t!("Parar cálculo", "Stop calculation"),
        )
        .clicked()
    {
        cancel.cancel();
    }
}

fn scan_rows(ui: &mut egui::Ui, s: &FolderStatistics, workers: usize) {
    let p = fluent::pal();
    let secs = s.elapsed.as_secs_f64().max(0.001);
    let rate = (s.files + s.folders) as f64 / secs;
    fluent::kv_row(ui, t!("Tempo", "Time"), &format_elapsed_precise(s.elapsed));
    fluent::kv_row(
        ui,
        t!("Velocidade", "Speed"),
        &tf!("{} itens/s", "{} items/s", format_integer(rate as u64)),
    );
    fluent::kv_row(
        ui,
        "Threads",
        &tf!("até {} workers", "up to {} workers", workers),
    );
    if s.skipped_links > 0 {
        fluent::kv_row(
            ui,
            t!("Ignorados", "Skipped"),
            &count_label(
                s.skipped_links,
                t!("link ou montagem", "link or mount"),
                t!("links ou montagens", "links or mounts"),
            ),
        );
    }
    if s.errors > 0 {
        fluent::kv_row(ui, t!("Sem acesso", "No access"), &format_integer(s.errors));
        for e in s.error_samples.iter().take(4) {
            ui.label(RichText::new(e).size(11.0).color(p.text_tertiary));
        }
    }
}
