//! Grupo Desempenho: threads de cópia e exclusão, modo de gravação e medição.
use kit_rune::prelude::*;
use kit_rune::rune::Icon;
use kit_rune::rune_kit::ControlSize;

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

/// Limites de inventário e execução para cada operação.
struct Preset {
    key: &'static str,
    label: &'static str,
    glyph: Option<&'static Icon>,
    copy: (usize, usize),
    delete: (usize, usize),
}

impl Preset {
    fn matches(&self, p: &ExplorerSettings) -> bool {
        self.copy == (p.copy_scanners, p.copy_workers)
            && self.delete == (p.delete_scanners, p.delete_workers)
    }

    fn apply(&self, p: &mut ExplorerSettings) {
        (p.copy_scanners, p.copy_workers) = self.copy;
        (p.delete_scanners, p.delete_workers) = self.delete;
    }
}

/// Projetos com muitos arquivos pequenos dividem a máquina com a IDE e o compilador.
fn dev_limits(threads: usize) -> (usize, usize) {
    (
        nearest_option((threads / 2).clamp(1, 8)),
        nearest_option((threads / 4).clamp(1, 4)),
    )
}

fn profiles(threads: usize) -> [Preset; 4] {
    let dev = dev_limits(threads);
    let max = (
        nearest_option((threads * 2).min(64)),
        nearest_option(threads.min(64)),
    );
    [
        Preset {
            key: "preset-default",
            label: t!("Padrão", "Default"),
            glyph: None,
            copy: (32, 8),
            delete: (32, 8),
        },
        Preset {
            key: "preset-slow",
            label: "HD/USB",
            glyph: Some(&icon::HARD_DRIVES),
            copy: (4, 2),
            delete: (4, 4),
        },
        Preset {
            key: "preset-dev",
            label: "Maquina DEV",
            glyph: None,
            copy: dev,
            delete: dev,
        },
        Preset {
            key: "preset-max",
            label: t!("NVMe máximo", "NVMe max"),
            glyph: Some(&icons::ROCKET_LAUNCH),
            copy: max,
            delete: max,
        },
    ]
}

impl GtApp {
    /// Depois de editar os limites ou reabrir o programa, o nome reflete os quatro valores reais.
    pub(in crate::gui) fn active_preset(&self) -> Option<&'static str> {
        profiles(self.threads)
            .into_iter()
            .find(|profile| profile.matches(&self.ctrl.state.settings))
            .map(|profile| profile.label)
    }

    pub(super) fn performance(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let group = card(
            k,
            t!("Desempenho (threads de E/S)", "Performance (I/O threads)"),
            "",
        )
        .gap(16.0)
        .children(self.thread_limits(k, layer))
        .child(self.presets(k))
        .child(self.write_mode(k, layer));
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
                    "Leitura de pastas em paralelo para cópias e alterações de permissões.",
                    "Parallel folder scanning for copies and permission changes."
                ),
                p.copy_scanners,
                |p| &mut p.copy_scanners,
            ),
            (
                "copy-workers",
                t!("Cópia: workers", "Copy: workers"),
                t!(
                    "Limite de cópias e alterações de permissões em paralelo. A fila de cópia considera a quantidade e o tamanho dos arquivos.",
                    "Limit for parallel copies and permission changes. The copy queue adjusts to the number and size of files."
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
        let preset = |profile: Preset| {
            let active = profile.matches(&self.ctrl.state.settings);
            let key = profile.key;
            let button = if active {
                primary(k, profile.label)
            } else {
                Button::new(profile.label)
            };
            match profile.glyph {
                Some(glyph) => button.icon(glyph),
                None => button,
            }
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut GtApp| s.set_pref(|p| profile.apply(p)))
            .build(k)
            .a11y_selected(active)
            .key(key)
        };
        let buttons = row()
            .w_full()
            .min_w(0.0)
            .gaps(8.0, 8.0)
            .flex_wrap()
            .children(profiles(threads).map(preset));
        let (scanners, workers) = dev_limits(threads);
        let thread_unit = if threads == 1 {
            t!("thread lógica", "logical thread")
        } else {
            t!("threads lógicas", "logical threads")
        };
        let scan_unit = if scanners == 1 { "scanner" } else { "scanners" };
        let worker_unit = if workers == 1 { "worker" } else { "workers" };
        let hint = tf!(
            "Maquina DEV limita o paralelismo para dar espaço à compilação. Com {threads} {thread_unit}, usa até {scanners} {scan_unit} e {workers} {worker_unit}.",
            "Maquina DEV limits concurrency to leave room for builds. With {threads} {thread_unit}, it uses up to {scanners} {scan_unit} and {workers} {worker_unit}."
        );
        let hint = tf!(
            "{hint} No Btrfs, o limite pode ser menor.",
            "{hint} Btrfs limits may be lower."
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
