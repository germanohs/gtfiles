//! Barra de status: última mensagem, seleção e totais da pasta.
use eframe::egui::{self, Align, Layout, RichText};
use std::time::{Duration, Instant};

use super::{GtApp, NARROW_W};
use crate::app::state::{AppState, OperationKind};
use crate::core::models::{
    directory_counts, format_decimal, format_integer, format_size, is_directory_counts,
};
use crate::fluent::{self, icon as I};

/// Evita piscar a barra em operações rápidas. A conclusão acorda a janela
/// pelo canal da consulta, então só agendamos o início do aviso.
fn pending_status(
    ctx: &egui::Context,
    since: &mut Option<Instant>,
    editing: bool,
    checking: bool,
) -> Option<&'static str> {
    const DELAY: Duration = Duration::from_millis(250);
    if !editing && !checking {
        *since = None;
        return None;
    }
    let start = since.get_or_insert_with(Instant::now);
    let elapsed = start.elapsed();
    if elapsed < DELAY {
        ctx.request_repaint_after(DELAY - elapsed);
        return None;
    }
    Some(if editing {
        t!("Aplicando alteração…", "Applying change…")
    } else {
        t!("Verificando destino…", "Checking destination…")
    })
}

impl GtApp {
    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, bytes: u64) {
        let checking = self.ctrl.state.operations.iter().any(|task| {
            task.is_running
                && task.progress.is_none()
                && matches!(task.kind, OperationKind::Copy | OperationKind::Move)
        });
        let pending = pending_status(
            ui.ctx(),
            &mut self.status_pending_since,
            self.undo.busy(),
            checking,
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(
                RichText::new(I::LIGHTNING)
                    .font(fluent::icon_font(13.0))
                    .color(fluent::accent().fill),
            );
            let wide = ui.available_width() > NARROW_W;
            if wide || pending.is_some() {
                status_message(ui, &self.ctrl.state, pending);
                if !wide {
                    return;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                if self.ctrl.state.settings.check_updates {
                    crate::gui::update::status_link(ui, &mut self.update_job);
                }
                if wide {
                    self.engine_info(ui);
                }
                self.totals(ui, bytes);
            });
        });
    }

    /// Threads em uso e o tempo da última listagem.
    fn engine_info(&self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let st = &self.ctrl.state;
        let threads = tf!(
            "{} threads · E/S {}",
            "{} threads · I/O {}",
            self.threads,
            self.io_threads
        );
        ui.label(RichText::new(threads).size(11.5).color(p.text_tertiary))
            .on_hover_ui(|ui| {
                ui.label(tf!(
                    "{} threads lógicas detectadas. Varreduras paralelas usam até {} requisições \
                     simultâneas (fila profunda para NVMe PCIe 4.0/5.0).\nCópia: {} scanners / {} \
                     workers · Exclusão: {} / {}",
                    "{} logical threads detected. Parallel scans use up to {} simultaneous requests \
                     (deep queue for NVMe PCIe 4.0/5.0).\nCopy: {} scanners / {} workers · \
                     Delete: {} / {}",
                    self.threads,
                    self.io_threads,
                    st.settings.copy_scanners,
                    st.settings.copy_workers,
                    st.settings.delete_scanners,
                    st.settings.delete_workers
                ));
            });
        if let Some(el) = st.last_load_elapsed {
            let ms = format!("{} ms", format_decimal(el.as_secs_f64() * 1000.0, 1));
            ui.label(RichText::new(ms).size(11.5).color(p.text_tertiary))
                .on_hover_text(t!(
                    "Tempo da última listagem/pesquisa",
                    "Time of the last listing/search"
                ));
        }
    }

    /// Seleção e conteúdo da pasta.
    fn totals(&self, ui: &mut egui::Ui, bytes: u64) {
        let st = &self.ctrl.state;
        let sel = self.selected.len() as u64;
        if sel > 0 {
            let sel = format_integer(sel);
            let text = if bytes > 0 {
                tf!(
                    "{} selecionado(s) · {}",
                    "{} selected · {}",
                    sel,
                    format_size(bytes)
                )
            } else {
                tf!("{} selecionado(s)", "{} selected", sel)
            };
            ui.label(RichText::new(text).size(11.5).color(fluent::accent().fill));
        }
        let text = format!(
            "{} · {}",
            directory_counts(st.dir_count as u64, st.file_count as u64),
            format_size(st.visible_bytes)
        );
        ui.label(
            RichText::new(text)
                .size(11.5)
                .color(fluent::pal().text_secondary),
        );
    }
}

/// Aviso de espera, "Pronto" ou o resultado da última ação.
fn status_message(ui: &mut egui::Ui, st: &AppState, pending: Option<&str>) {
    let p = fluent::pal();
    let shown = if let Some(message) = pending {
        message
    } else if !st.is_loading && is_directory_counts(&st.status) {
        t!("Pronto", "Ready")
    } else {
        st.status.as_str()
    };
    let failed = ["Falha", "Não foi", "Fail", "Could not"]
        .iter()
        .any(|mark| shown.contains(mark));
    let color = if failed { p.critical } else { p.text_secondary };
    ui.add(egui::Label::new(RichText::new(shown).size(12.0).color(color)).truncate());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aviso_na_barra_so_aparece_em_consultas_demoradas_e_some_ao_concluir() {
        let ctx = egui::Context::default();
        let mut since = None;
        assert_eq!(pending_status(&ctx, &mut since, true, false), None);
        assert!(since.is_some());
        since = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(
            pending_status(&ctx, &mut since, true, true),
            Some(t!("Aplicando alteração…", "Applying change…"))
        );
        assert_eq!(
            pending_status(&ctx, &mut since, false, true),
            Some(t!("Verificando destino…", "Checking destination…"))
        );
        assert_eq!(pending_status(&ctx, &mut since, false, false), None);
        assert!(since.is_none());
    }
}
