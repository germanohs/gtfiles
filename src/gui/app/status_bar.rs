//! Barra de status: última mensagem, versão nova, seleção e totais da pasta.
use std::time::{Duration, Instant};

use kit_rune::prelude::*;
use kit_rune::rune::WakeKey;
use kit_rune::rune_kit::{ButtonVariant, ControlSize};

use super::{GtApp, NARROW_W, Request};
use crate::app::state::OperationKind;
use crate::app::update_check;
use crate::core::models::{
    directory_counts, format_decimal, format_integer, format_size, is_directory_counts,
};
use crate::gui::icons;

/// Espera antes de avisar que uma edição ou a conferência do destino está demorando, para a barra
/// não piscar em operações rápidas.
const PENDING_DELAY: Duration = Duration::from_millis(250);

impl GtApp {
    /// Marca o início da espera e inicia, uma vez, a consulta de versão nova.
    pub(super) fn poll_status(&mut self, tx: &mut Tx) -> bool {
        let checking = self.ctrl.state.operations.iter().any(|task| {
            task.is_running
                && task.progress.is_none()
                && matches!(task.kind, OperationKind::Copy | OperationKind::Move)
        });
        let before = self.status_late;
        if self.undo.busy() || checking {
            let since = *self.status_pending_since.get_or_insert_with(Instant::now);
            let left = PENDING_DELAY.checked_sub(since.elapsed());
            self.status_late = left.is_none();
            if let Some(left) = left {
                tx.wake_after_key(WakeKey::new(3), left + Duration::from_millis(1));
            }
        } else {
            self.status_pending_since = None;
            self.status_late = false;
        }
        // Falha de rede fica em silêncio. Testes e capturas não consultam a rede.
        if update_check::SUPPORTED
            && self.ctrl.state.settings.check_updates
            && matches!(self.update_job, Request::Idle)
            && !cfg!(test)
            && !kit_rune::rune::is_headless()
        {
            self.update_job = Request::start(&self.waker, update_check::check);
        }
        self.update_job.poll() || before != self.status_late
    }

    pub(super) fn status_bar(&self, k: &Kit, width: f32) -> El {
        let update = self.update_link(k, width);
        // O aviso aparece depois de abrir a janela. Reserve seu espaço antes
        // de decidir se cabem os indicadores secundários.
        let available = width - if update.is_some() { 204.0 } else { 0.0 };
        let wide = available > NARROW_W;
        let pending = self
            .status_late
            .then(|| {
                if self.undo.busy() {
                    t!("Aplicando alteração…", "Applying change…")
                } else {
                    t!("Verificando destino…", "Checking destination…")
                }
            })
            .or_else(|| {
                self.list
                    .sorting
                    .is_some()
                    .then(|| t!("Ordenando…", "Sorting…"))
            });
        let bar = row()
            .key("status")
            .w_full()
            .h(28.0)
            .px(12.0)
            .gap(12.0)
            .items_center()
            .fill(k.c.bg_deep)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
            .child(icon(&icons::LIGHTNING, 13.0).color(k.c.text_accent))
            .child(self.status_message(k, pending));
        if !wide && pending.is_some() {
            return bar;
        }
        let engine = if wide {
            self.engine_info(k)
        } else {
            Vec::new()
        };
        bar.children(self.totals(k, available))
            .children(engine)
            .children(update)
    }

    /// Aviso de espera, "Pronto" ou o resultado da última ação.
    fn status_message(&self, k: &Kit, pending: Option<&str>) -> El {
        let st = &self.ctrl.state;
        let dragged = self.drag_message();
        let shown = match dragged.as_deref().or(pending) {
            Some(message) => message,
            None if !st.is_loading && is_directory_counts(&st.status) => t!("Pronto", "Ready"),
            None => st.status.as_str(),
        };
        let failed = ["Falha", "Não foi", "Fail", "Could not"]
            .iter()
            .any(|mark| shown.contains(mark));
        text(shown)
            .key("status-message")
            .role("status")
            .help(shown.to_owned())
            .font(k.ty.small)
            .color(if failed {
                k.c.danger.fg
            } else {
                k.c.text_muted
            })
            .truncate()
            .grow(1.0)
            .min_w(132.0)
    }

    /// Perfil de cópia e exclusão, processador e tempo da última listagem.
    fn engine_info(&self, k: &Kit) -> Vec<El> {
        let st = &self.ctrl.state;
        let small = |shown: String| text(shown).font(k.ty.small).color(k.c.text_muted);
        let (threads, io) = (self.threads, self.io_threads);
        let profile = self
            .active_preset()
            .unwrap_or(t!("Personalizado", "Custom"));
        let help = tf!(
            "{} threads lógicas detectadas. Varreduras paralelas usam até {} requisições \
             simultâneas (fila profunda para NVMe PCIe 4.0/5.0).\nCópia: {} scanners / {} \
             workers · Exclusão: {} / {}",
            "{} logical threads detected. Parallel scans use up to {} simultaneous requests \
             (deep queue for NVMe PCIe 4.0/5.0).\nCopy: {} scanners / {} workers · \
             Delete: {} / {}",
            threads,
            io,
            st.settings.copy_scanners,
            st.settings.copy_workers,
            st.settings.delete_scanners,
            st.settings.delete_workers
        );
        let mut shown = vec![small(format!("{threads} threads · {profile}")).help(help)];
        if let Some(elapsed) = st.last_load_elapsed {
            let ms = format!("{} ms", format_decimal(elapsed.as_secs_f64() * 1000.0, 1));
            shown.push(small(ms).help(t!(
                "Tempo da última listagem/pesquisa",
                "Time of the last listing/search"
            )));
        }
        shown
    }

    /// Seleção e conteúdo da pasta.
    fn totals(&self, k: &Kit, available: f32) -> Vec<El> {
        let st = &self.ctrl.state;
        let mut shown = Vec::new();
        let folder = format!(
            "{} · {}",
            directory_counts(st.dir_count as u64, st.file_count as u64),
            format_size(st.visible_bytes)
        );
        if !self.selected.is_empty() {
            let count = format_integer(self.selected.len() as u64);
            let (_, bytes) = self.selection_totals();
            let label = if bytes > 0 {
                let size = format_size(bytes);
                tf!(
                    "{count} selecionado(s) · {size}",
                    "{count} selected · {size}"
                )
            } else {
                tf!("{count} selecionado(s)", "{count} selected")
            };
            // Com pouco espaço, a seleção tem prioridade. O total da
            // pasta continua disponível na dica.
            let compact = available < 1000.0;
            let help = if compact {
                format!("{label}\n{folder}")
            } else {
                label.clone()
            };
            shown.push(
                text(label)
                    .key("selection-totals")
                    .font(k.ty.small)
                    .color(k.c.text_accent)
                    .truncate()
                    .min_w(0.0)
                    .help(help),
            );
            if compact {
                return shown;
            }
        }
        shown.push(
            text(folder.clone())
                .key("folder-totals")
                .font(k.ty.small)
                .color(k.c.text_muted)
                .truncate()
                .min_w(0.0)
                .help(folder),
        );
        shown
    }

    /// Aviso de versão nova, com link para a página da release.
    fn update_link(&self, k: &Kit, width: f32) -> Option<El> {
        if !self.ctrl.state.settings.check_updates {
            return None;
        }
        let Request::Done(Ok(Some(version))) = &self.update_job else {
            return None;
        };
        let url = format!("{}/tag/v{version}", update_check::RELEASES);
        let label = tf!(
            "Nova versão {version} disponível",
            "Version {version} available"
        );
        Some(
            Button::new(if width < 900.0 || version.len() > 12 {
                t!("Nova versão", "New version").to_owned()
            } else {
                label.clone()
            })
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Mini)
            .help(t!(
                "Abrir a página de download no navegador",
                "Open the download page in the browser"
            ))
            .on_press(move |_: &mut GtApp| crate::gui::desktop::open_in_browser(&url))
            .build(k)
            .key("update")
            .label(label)
            .keyboard_focus_only(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::OperationTask;
    use crate::gui::app::tests::{Folder, open};

    #[test]
    fn a_barra_avisa_quando_a_conferencia_do_destino_demora() {
        let dir = Folder::new("espera");
        let mut rt = open(&dir.0, (1000.0, 600.0), true);
        rt.update(|s, _| {
            s.ctrl.state.operations.push(OperationTask {
                id: 1,
                kind: OperationKind::Copy,
                summary: String::new(),
                profile: s.ctrl.state.settings.get_operation_profile(false),
                cancel: None,
                finished_at: None,
                progress: None,
                simple_percent: None,
                status_text: String::new(),
                is_running: true,
                cancelled: false,
                error_count: 0,
                error_samples: Vec::new(),
            });
        });
        rt.frame(1.0 / 60.0);
        let shown = |rt: &kit_rune::rune::Runtime<GtApp>| {
            let waiting = t!("Verificando destino…", "Checking destination…");
            rt.find_by_role("status", waiting).is_ok()
        };
        assert!(!shown(&rt), "ainda não");
        std::thread::sleep(PENDING_DELAY);
        rt.frame(1.0 / 60.0);
        assert!(shown(&rt));
    }
}
