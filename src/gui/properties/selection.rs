//! Conteúdo da janela para arquivos e pastas.
use kit_rune::prelude::*;
use kit_rune::rune_kit::{Callout, Progress};

use super::data::{FolderScan, Properties};
use super::parts::{divider, facts, heading, size_with_bytes, title_row};
use crate::app::folder_stats::{FolderScanState, FolderStatistics};
use crate::core::models::{
    count_label, format_datetime_full, format_elapsed_precise, format_integer,
};
use crate::gui::app::GtApp;
use crate::gui::filelist::item_icon;
use crate::gui::icons;

/// `scan` só existe quando há pastas para somar.
pub(super) fn body(
    k: &Kit,
    id: u64,
    props: &Properties,
    scan: Option<&FolderScan>,
    workers: usize,
) -> El {
    let warning = props.warning.as_ref().map(|warning| {
        Callout::warning()
            .title(t!("Totais parciais", "Partial totals"))
            .description(warning.as_str())
            .wrap_anywhere()
            .build(k)
            .key("partial")
    });
    let title = match &props.item {
        Some(item) => {
            let (glyph, color) = item_icon(k, item);
            title_row(k, glyph, color, &item.name, &item.type_label())
        }
        None => {
            let shown = tf!(
                "{} itens selecionados",
                "{} items selected",
                format_integer(props.count as u64)
            );
            title_row(k, &icons::STACK, k.c.text_accent, &shown, "")
        }
    };
    let failed = scan.and_then(FolderScan::error).map(|error| {
        text(error)
            .font(k.ty.body)
            .color(k.c.warning.fg)
            .wrap_anywhere()
            .key("scan-error")
    });
    let calculation = scan
        .filter(|scan| scan.error().is_none())
        .map(|scan| scan_progress(k, id, scan.latest.as_ref(), workers));
    col()
        .w_full()
        .gap(16.0)
        .children(warning)
        .child(title.key("title"))
        .children(failed)
        .child(details(k, props, scan).key("details"))
        .children(calculation.map(|c| c.key("calculation")))
}

fn details(k: &Kit, props: &Properties, scan: Option<&FolderScan>) -> El {
    let mut rows = Vec::new();
    if let Some(item) = &props.item {
        rows.push((t!("Local", "Location"), item.location()));
    }
    let (files, folders, bytes) = match scan.and_then(|scan| scan.latest.as_ref()) {
        Some(s) => (s.files, s.folders, s.bytes),
        None => (props.files, 0, props.bytes),
    };
    if scan.and_then(FolderScan::error).is_none() {
        rows.push((t!("Tamanho", "Size"), size_with_bytes(bytes)));
        if scan.is_some() {
            let files = count_label(files, t!("arquivo", "file"), t!("arquivos", "files"));
            let folders = count_label(folders, t!("pasta", "folder"), t!("pastas", "folders"));
            rows.push((t!("Conteúdo", "Contents"), format!("{files} · {folders}")));
        }
    }
    if let Some(item) = &props.item {
        rows.push((t!("Criado", "Created"), item.created_full()));
        rows.push((t!("Modificado", "Modified"), item.modified_full()));
        let accessed = format_datetime_full(item.accessed);
        rows.push((t!("Acessado", "Accessed"), accessed));
        let extra = props.extra_props.iter();
        rows.extend(extra.map(|(label, value)| (label.as_str(), value.clone())));
        if let Some(target) = &props.symlink_target {
            rows.push((t!("Aponta para", "Points to"), target.clone()));
        }
    }
    facts(k, t!("Detalhes", "Details"), rows)
}

/// Soma das subpastas em paralelo, com o botão para parar.
fn scan_progress(k: &Kit, id: u64, stats: Option<&FolderStatistics>, workers: usize) -> El {
    let running = stats.is_none_or(|s| s.state == FolderScanState::Reading);
    let (state, label) = match stats.map(|s| s.state) {
        Some(FolderScanState::Completed) => (k.c.success, t!("Concluído", "Completed")),
        Some(FolderScanState::Cancelled) => {
            (k.c.warning, t!("Cancelado (parcial)", "Canceled (partial)"))
        }
        _ => (k.c.info, t!("Lendo…", "Reading…")),
    };
    let title = t!("Cálculo paralelo", "Parallel calculation");
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icon(&icon::CPU, 18.0).color(k.c.text_muted).a11y_hidden())
        .child(heading(title).grow(1.0))
        .child(status(k, state, label));
    let bar = running.then(|| {
        Progress::new(None)
            .color(k.c.text_accent)
            .build(k)
            .label(title)
            .key("scan-bar")
    });
    let folder = stats.filter(|_| running).map(|s| {
        text(s.current_folder.as_str())
            .font(k.ty.small)
            .color(k.c.text_muted)
            .truncate()
            .key("scan-folder")
    });
    let stop = running.then(|| {
        let button = Button::new(t!("Parar cálculo", "Stop calculation"))
            .icon(&icon::STOP)
            .on_press(move |s: &mut GtApp| {
                if let Some(window) = s.properties.window_mut(id) {
                    window.cancel.cancel();
                }
            })
            .build(k)
            .key("stop-scan");
        row().key("stop-row").child(button)
    });
    col()
        .w_full()
        .gap(12.0)
        .child(divider(k))
        .child(head)
        .children(bar)
        .children(stats.map(|s| scan_rows(k, s, workers).key("scan-rows")))
        .children(folder)
        .children(stop)
}

fn scan_rows(k: &Kit, s: &FolderStatistics, workers: usize) -> El {
    let secs = s.elapsed.as_secs_f64().max(0.001);
    let rate = (s.files + s.folders) as f64 / secs;
    let mut rows = vec![
        (t!("Tempo", "Time"), format_elapsed_precise(s.elapsed)),
        (
            t!("Velocidade", "Speed"),
            tf!("{} itens/s", "{} items/s", format_integer(rate as u64)),
        ),
        (
            "Threads",
            tf!("até {} workers", "up to {} workers", workers),
        ),
    ];
    if s.skipped_links > 0 {
        rows.push((
            t!("Ignorados", "Skipped"),
            count_label(
                s.skipped_links,
                t!("link ou montagem", "link or mount"),
                t!("links ou montagens", "links or mounts"),
            ),
        ));
    }
    if s.errors > 0 {
        rows.push((t!("Sem acesso", "No access"), format_integer(s.errors)));
    }
    let samples = s.error_samples.iter().take(4).map(|sample| {
        text(sample.as_str())
            .font(k.ty.small)
            .color(k.c.text_muted)
            .wrap_anywhere()
    });
    col()
        .w_full()
        .gap(4.0)
        .child(facts(k, t!("Andamento", "Progress"), rows))
        .children(samples)
}
