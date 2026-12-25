//! Página do explorador: disposição dos painéis em torno da lista de arquivos.
use eframe::egui::{self, Margin, Stroke};

use super::{GtApp, NARROW_W};
use crate::fluent;

/// Faixa fixa no alto da página, na cor da camada de conteúdo.
fn top_bar(ui: &mut egui::Ui, id: &'static str, height: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Panel::top(id)
        .exact_size(height)
        .show_separator_line(false)
        .frame(
            egui::Frame::NONE
                .fill(fluent::pal().layer)
                .inner_margin(Margin::symmetric(10, 0)),
        )
        .show(ui, add);
}

impl GtApp {
    /// Página Explorador: abas, endereço e barra de comandos na camada base; árvore de pastas e
    /// detalhes nas laterais; a lista de arquivos na camada de conteúdo (padrão do Windows 11).
    pub(super) fn explorer_page(&mut self, ui: &mut egui::Ui, win_w: f32) {
        egui::Panel::top("gt-titlebar")
            .exact_size(44.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin {
                left: 0,
                right: 8,
                top: 0,
                bottom: 0,
            }))
            .show(ui, |ui| self.title_strip(ui));

        top_bar(ui, "gt-address", 48.0, |ui| self.address_row(ui));

        let narrow = ui.available_width() < NARROW_W;
        let commands_h = if ui.available_width() < 520.0 {
            84.0
        } else {
            46.0
        };
        top_bar(ui, "gt-commands", commands_h, |ui| self.list_toolbar(ui));

        let (dirs, bytes) = self.selection_totals();
        egui::Panel::bottom("gt-status")
            .exact_size(28.0)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(14, 0)))
            .show(ui, |ui| self.status_bar(ui, bytes));

        if self.ops_open {
            self.operations_panel(ui);
        }

        if !narrow {
            egui::Panel::left("gt-sidebar")
                .resizable(true)
                .default_size(250.0)
                .size_range(180.0..=420.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin {
                    left: 4,
                    right: 6,
                    top: 6,
                    bottom: 6,
                }))
                .show(ui, |ui| self.sidebar(ui));
        }

        if self.show_details && win_w > 1000.0 {
            egui::Panel::right("gt-details")
                .resizable(true)
                .default_size(300.0)
                .size_range(230.0..=460.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(Margin::same(16)))
                .show(ui, |ui| self.details_panel(ui, dirs, bytes));
        }

        fluent::content_layer(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(Margin {
                    left: 8,
                    right: 8,
                    top: 4,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    self.file_list(ui);
                });
        });
    }

    fn operations_panel(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        egui::Panel::bottom("gt-ops")
            .resizable(true)
            .default_size(220.0)
            .size_range(120.0..=520.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .stroke(Stroke::new(1.0, p.stroke_divider))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                egui::Sides::new().show(
                    ui,
                    |ui| {
                        ui.label(fluent::body_strong(t!("Operações", "Operations")));
                    },
                    |ui| {
                        if fluent::icon_button(
                            ui,
                            fluent::icon::X,
                            t!("Fechar painel", "Close panel"),
                        )
                        .clicked()
                        {
                            self.ops_open = false;
                            self.ops_auto_close = None;
                        }
                    },
                );
                egui::ScrollArea::vertical()
                    .id_salt("ops-panel")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.operations_list(ui));
            });
    }
}
