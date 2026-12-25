//! Andamento da tarefa em curso ou o resultado da última.
use eframe::egui;

use super::{DRIVE_WEB, DrivePanel, Task};
use crate::core::models::{fmt_eta, fmt_rate, format_size};
use crate::fluent::*;
use crate::gui::desktop::open_in_browser;

impl DrivePanel {
    pub(super) fn status_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(task) = &mut self.task {
            card(ui, |ui| task_card(ui, task, &mut self.setup));
            ui.add_space(SP_S);
        } else if let Some((error, text)) = &self.notice {
            let severity = if *error {
                Severity::Error
            } else {
                Severity::Success
            };
            if info_bar(ui, severity, "", text, true) {
                self.notice = None;
            }
            ui.add_space(SP_S);
        }
    }
}

fn task_card(ui: &mut egui::Ui, task: &mut Task, setup: &mut bool) {
    ui.label(body_strong(&task.stage));
    if let Some(prompt) = task.login_prompt {
        ui.label(body(prompt));
    }
    let stats = &task.stats;
    let fraction = (stats.total_bytes > 0).then(|| stats.bytes as f32 / stats.total_bytes as f32);
    progress_bar(ui, fraction, ui.available_width());
    ui.horizontal_wrapped(|ui| {
        if let Some(url) = &task.login_url
            && button(
                ui,
                BtnKind::Standard,
                Some(icon::GLOBE),
                t!("Reabrir navegador", "Reopen browser"),
            )
            .clicked()
        {
            open_in_browser(url);
        }
        if stats.total_bytes > 0 {
            ui.label(caption(format!(
                "{} / {}  ·  {}  ·  ETA {}",
                format_size(stats.bytes),
                format_size(stats.total_bytes),
                fmt_rate(stats.speed),
                fmt_eta(stats.total_bytes.saturating_sub(stats.bytes), stats.speed)
            )));
        }
        if button(
            ui,
            BtnKind::Standard,
            Some(icon::X),
            t!("Cancelar", "Cancel"),
        )
        .clicked()
        {
            task.cancel.cancel();
        }
    });
    // O Google pode exibir o erro apenas no navegador. Não dependa
    // do retorno do OAuth para a pessoa poder sair dessa tela.
    if task.login_prompt.is_some() {
        login_options(ui, task, setup);
    }
}

/// Saídas para quem ficou preso no login pelo navegador.
fn login_options(ui: &mut egui::Ui, task: &mut Task, setup: &mut bool) {
    ui.add_space(SP_S);
    ui.label(body_strong(t!(
        "Apareceu o erro 403 de limite de login?",
        "Did you see a 403 sign-in rate limit error?"
    )));
    ui.label(caption(t!(
        "Escolha outra opção para encerrar esta tentativa. Sua seleção será mantida.",
        "Choose another option to end this attempt and keep your selection."
    )));
    ui.horizontal_wrapped(|ui| {
        let web = button(
            ui,
            BtnKind::Standard,
            Some(icon::GLOBE),
            t!("Abrir o Drive", "Open Drive"),
        )
        .clicked();
        let own = button(
            ui,
            BtnKind::Standard,
            Some(icon::USER),
            t!("Configurar conexão própria", "Set up your own connection"),
        )
        .clicked();
        if web || own {
            task.switched_login = true;
            task.cancel.cancel();
            *setup = own;
            if web {
                open_in_browser(DRIVE_WEB);
            }
        }
    });
}
