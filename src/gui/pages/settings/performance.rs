//! Grupo Desempenho: threads de cópia e exclusão, modo de gravação e medição.
use eframe::egui;

use super::Changes;
use crate::core::settings::{ExplorerSettings, PARALLEL_OPTIONS};
use crate::fluent::{icon as I, *};
use crate::gui::controls::choice;

const THREADS_W: f32 = 96.0;

fn nearest_option(v: usize) -> usize {
    *PARALLEL_OPTIONS
        .iter()
        .min_by_key(|o| o.abs_diff(v))
        .unwrap_or(&8)
}

/// Cópia e exclusão, cada uma com (scanners, workers).
fn set_threads(s: &mut ExplorerSettings, copy: (usize, usize), delete: (usize, usize)) {
    (s.copy_scanners, s.copy_workers) = copy;
    (s.delete_scanners, s.delete_workers) = delete;
}

pub(super) fn group(
    ui: &mut egui::Ui,
    s: &mut ExplorerSettings,
    threads: usize,
    changes: &mut Changes,
) {
    let title = t!("Desempenho (threads de E/S)", "Performance (I/O threads)");
    settings_group(ui, title, |ui| {
        thread_limits(ui, s, changes);
        presets(ui, s, threads, changes);
        #[cfg(target_os = "linux")]
        write_mode(ui, s, changes);
        settings_card(
            ui,
            Some(icon::CLOCK),
            t!("Atualização do progresso", "Progress update"),
            t!(
                "Intervalo entre medições de velocidade.",
                "Interval between speed measurements."
            ),
            |ui| {
                changes.save |= choice(
                    ui,
                    "refresh",
                    &mut s.refresh_interval_seconds,
                    &[(1, "1 s"), (2, "2 s")],
                    THREADS_W,
                );
            },
        );
    });
}

fn thread_limits(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let options: Vec<_> = PARALLEL_OPTIONS
        .iter()
        .map(|&n| (n, n.to_string()))
        .collect();
    for (id, title, description, value) in [
        (
            "cs",
            t!("Cópia: scanners", "Copy: scanners"),
            t!(
                "Inventário em paralelo (fila profunda no NVMe).",
                "Parallel inventory (deep queue on NVMe)."
            ),
            &mut s.copy_scanners,
        ),
        (
            "cw",
            t!("Cópia: workers", "Copy: workers"),
            t!(
                "Limite de cópias em paralelo. A fila considera a quantidade e o tamanho dos arquivos.",
                "Maximum parallel copies. The queue adjusts to the number and size of files."
            ),
            &mut s.copy_workers,
        ),
        (
            "ds",
            t!("Exclusão: scanners", "Delete: scanners"),
            t!("Inventário em paralelo.", "Parallel inventory."),
            &mut s.delete_scanners,
        ),
        (
            "dw",
            t!("Exclusão: workers", "Delete: workers"),
            t!(
                "Arquivos excluídos ao mesmo tempo.",
                "Files deleted at the same time."
            ),
            &mut s.delete_workers,
        ),
    ] {
        settings_card(ui, Some(icon::CPU), title, description, |ui| {
            changes.save |= choice(ui, id, value, &options, THREADS_W);
        });
    }
}

fn presets(ui: &mut egui::Ui, s: &mut ExplorerSettings, threads: usize, changes: &mut Changes) {
    settings_card(
        ui,
        Some(I::ROCKET_LAUNCH),
        t!("Perfis prontos", "Presets"),
        &tf!(
            "{threads} threads lógicas detectadas. Em btrfs o motor limita sozinho os workers.",
            "{threads} logical threads detected. On btrfs the engine limits the workers by itself."
        ),
        |ui| {
            let max = (
                nearest_option((threads * 2).min(64)),
                nearest_option(threads.min(64)),
            );
            let presets = [
                (None, t!("Padrão", "Default"), (32, 8), (32, 8)),
                (Some(icon::HARD_DRIVES), "HD/USB", (4, 2), (4, 4)),
                (
                    Some(I::ROCKET_LAUNCH),
                    t!("NVMe máximo", "NVMe max"),
                    max,
                    max,
                ),
            ];
            for (icon, label, copy, delete) in presets {
                if button(ui, BtnKind::Standard, icon, label).clicked() {
                    set_threads(s, copy, delete);
                    changes.save = true;
                }
            }
        },
    );
}

#[cfg(target_os = "linux")]
fn write_mode(ui: &mut egui::Ui, s: &mut ExplorerSettings, changes: &mut Changes) {
    let modes = [
        (
            false,
            t!("Padrão (cache do sistema)", "Default (system cache)"),
        ),
        (true, t!("Gravação contínua", "Continuous writing")),
    ];
    let description = if s.continuous_write {
        t!(
            "Em discos locais, grava durante a leitura e aguarda a sincronização dos dados de arquivos a partir de 32 MiB.",
            "On local drives, write while reading and wait for data to sync for files of 32 MiB or more."
        )
    } else {
        t!(
            "Usa o cache do Linux. A cópia pode terminar enquanto o sistema ainda grava os dados no disco.",
            "Uses the Linux cache. Copying can finish while the system is still writing data to the drive."
        )
    };
    settings_card(
        ui,
        Some(icon::HARD_DRIVES),
        t!("Modo de gravação", "Write mode"),
        description,
        |ui| {
            changes.save |= choice(
                ui,
                "write_mode",
                &mut s.continuous_write,
                &modes,
                super::CHOICE_W,
            );
        },
    );
}
