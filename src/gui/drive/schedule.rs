//! Plano de backup agendado.
use eframe::egui;

use super::{DrivePanel, label};
use crate::app::drive::{Frequency, Remote, Schedule};
use crate::fluent::*;
use crate::gui::controls::choice;

fn frequency_label(frequency: Frequency) -> &'static str {
    match frequency {
        Frequency::Daily => t!("Diário", "Daily"),
        Frequency::Weekly => t!("Semanal", "Weekly"),
        Frequency::Monthly => t!("Mensal", "Monthly"),
    }
}

impl DrivePanel {
    pub(super) fn schedule_ui(&mut self, ui: &mut egui::Ui, remote: Option<&Remote>) {
        expander(
            ui,
            "drive-schedule",
            t!("Backup agendado", "Scheduled backup"),
            self.schedule.is_some(),
            |ui| {
                ui.label(caption(t!("Um plano por usuário. Executa com o GT Files aberto ou na próxima abertura, se estiver atrasado.","One plan per user. Runs while GT Files is open or at the next launch if overdue.")));
                if self.schedule.is_some() {
                    self.current_plan(ui);
                } else {
                    self.new_plan(ui, remote);
                }
            },
        );
    }

    fn current_plan(&mut self, ui: &mut egui::Ui) {
        let Some(plan) = &self.schedule else {
            return;
        };
        let frequency = frequency_label(plan.frequency);
        ui.label(body(tf!(
            "{frequency} · {} · Próximo: {}",
            "{frequency} · {} · Next: {}",
            label(&plan.remote),
            plan.next_run()
        )));
        ui.collapsing(
            tf!("{} origem(ns)", "{} source(s)", plan.sources.len()),
            |ui| {
                for path in &plan.sources {
                    ui.label(caption(path.display().to_string()));
                }
            },
        );
        if button(
            ui,
            BtnKind::Standard,
            None,
            t!("Desativar agendamento", "Disable schedule"),
        )
        .clicked()
        {
            match plan.remove() {
                Ok(()) => self.schedule = None,
                Err(e) => self.notice = Some((true, e.to_string())),
            }
        }
    }

    fn new_plan(&mut self, ui: &mut egui::Ui, remote: Option<&Remote>) {
        let options = [Frequency::Daily, Frequency::Weekly, Frequency::Monthly]
            .map(|frequency| (frequency, frequency_label(frequency)));
        ui.horizontal_wrapped(|ui| {
            choice(ui, "frequency", &mut self.frequency, &options, 142.0);
            if enabled_if(ui, remote.is_some() && !self.sources.is_empty(), |ui| {
                button(
                    ui,
                    BtnKind::Standard,
                    Some(icon::CLOCK),
                    t!("Agendar seleção", "Schedule selection"),
                )
            })
            .clicked()
                && let Some(r) = remote
            {
                match Schedule::create(r.clone(), self.sources.clone(), self.frequency) {
                    Ok(plan) => self.schedule = Some(plan),
                    Err(e) => self.notice = Some((true, e.to_string())),
                }
            }
        });
    }
}
