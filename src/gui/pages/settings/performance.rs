//! Grupo Desempenho: threads de cópia e exclusão, modo de gravação e medição.
use kit_rune::prelude::*;
use kit_rune::rune::Icon;

use super::controls::{Pref, segments};
use crate::core::settings::{ExplorerSettings, PARALLEL_OPTIONS};
use crate::gui::app::GtApp;
use crate::gui::icons;

const THREADS_W: f32 = 80.0;

fn nearest_option(v: usize) -> usize {
    *PARALLEL_OPTIONS
        .iter()
        .min_by_key(|o| o.abs_diff(v))
        .unwrap_or(&8)
}

/// Cópia e exclusão, cada uma com (scanners, workers).
fn set_threads(p: &mut ExplorerSettings, copy: (usize, usize), delete: (usize, usize)) {
    (p.copy_scanners, p.copy_workers) = copy;
    (p.delete_scanners, p.delete_workers) = delete;
}

impl GtApp {
    pub(super) fn performance(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let mut group = card(
            k,
            t!("Desempenho (threads de E/S)", "Performance (I/O threads)"),
            "",
        )
        .gap(16.0)
        .children(self.thread_limits(k, layer))
        .child(self.presets(k));
        if cfg!(target_os = "linux") {
            group = group.child(self.write_mode(k, layer));
        }
        let name = t!("Atualização do progresso", "Progress update");
        let refresh = segments(
            k,
            "refresh",
            name,
            &[(1, "1 s"), (2, "2 s")],
            self.ctrl.state.settings.refresh_interval_seconds,
            |p| &mut p.refresh_interval_seconds,
        );
        let hint = t!(
            "Intervalo entre medições de velocidade.",
            "Interval between speed measurements."
        );
        group.child(setting(k, name, hint, refresh))
    }

    fn thread_limits(&self, k: &Kit, layer: &mut Vec<El>) -> [El; 4] {
        let p = &self.ctrl.state.settings;
        let options: Vec<_> = PARALLEL_OPTIONS
            .iter()
            .map(|&n| (n, n.to_string()))
            .collect();
        let limits: [(_, _, _, _, Pref<usize>); 4] = [
            (
                "copy-scanners",
                t!("Cópia: scanners", "Copy: scanners"),
                t!(
                    "Inventário em paralelo (fila profunda no NVMe).",
                    "Parallel inventory (deep queue on NVMe)."
                ),
                p.copy_scanners,
                |p| &mut p.copy_scanners,
            ),
            (
                "copy-workers",
                t!("Cópia: workers", "Copy: workers"),
                t!(
                    "Limite de cópias em paralelo. A fila considera a quantidade e o tamanho dos arquivos.",
                    "Maximum parallel copies. The queue adjusts to the number and size of files."
                ),
                p.copy_workers,
                |p| &mut p.copy_workers,
            ),
            (
                "delete-scanners",
                t!("Exclusão: scanners", "Delete: scanners"),
                t!("Inventário em paralelo.", "Parallel inventory."),
                p.delete_scanners,
                |p| &mut p.delete_scanners,
            ),
            (
                "delete-workers",
                t!("Exclusão: workers", "Delete: workers"),
                t!(
                    "Arquivos excluídos ao mesmo tempo.",
                    "Files deleted at the same time."
                ),
                p.delete_workers,
                |p| &mut p.delete_workers,
            ),
        ];
        limits.map(|(key, title, hint, current, pref)| {
            let list = self.choice(k, layer, key, title, THREADS_W, &options, current, pref);
            setting(k, title, hint, list)
        })
    }

    fn presets(&self, k: &Kit) -> El {
        let threads = self.threads;
        let max = (
            nearest_option((threads * 2).min(64)),
            nearest_option(threads.min(64)),
        );
        let preset =
            |key: &'static str, glyph: Option<&'static Icon>, label: &str, copy, delete| {
                let button = Button::new(label);
                match glyph {
                    Some(glyph) => button.icon(glyph),
                    None => button,
                }
                .on_press(move |s: &mut GtApp| s.set_pref(|p| set_threads(p, copy, delete)))
                .build(k)
                .key(key)
            };
        let buttons = row()
            .gaps(8.0, 8.0)
            .flex_wrap()
            .child(preset(
                "preset-default",
                None,
                t!("Padrão", "Default"),
                (32, 8),
                (32, 8),
            ))
            .child(preset(
                "preset-slow",
                Some(&icon::HARD_DRIVES),
                "HD/USB",
                (4, 2),
                (4, 4),
            ))
            .child(preset(
                "preset-max",
                Some(&icons::ROCKET_LAUNCH),
                t!("NVMe máximo", "NVMe max"),
                max,
                max,
            ));
        let hint = tf!(
            "{threads} threads lógicas detectadas. Em btrfs o motor limita sozinho os workers.",
            "{threads} logical threads detected. On btrfs the engine limits the workers by itself."
        );
        setting(k, t!("Perfis prontos", "Presets"), &hint, buttons)
    }

    fn write_mode(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let on = self.ctrl.state.settings.continuous_write;
        let name = t!("Modo de gravação", "Write mode");
        let hint = if on {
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
        let modes = [
            (
                false,
                t!("Padrão (cache do sistema)", "Default (system cache)").to_string(),
            ),
            (
                true,
                t!("Gravação contínua", "Continuous writing").to_string(),
            ),
        ];
        let list = self.choice(k, layer, "write-mode", name, 232.0, &modes, on, |p| {
            &mut p.continuous_write
        });
        setting(k, name, hint, list)
    }
}
