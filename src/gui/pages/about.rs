//! Página Sobre: versão, compilação e ambiente.
use eframe::egui;

use crate::build_info;
use crate::fluent::{self, *};
use crate::gui::app::GtApp;

impl GtApp {
    pub fn about_page(&mut self, ui: &mut egui::Ui) {
        let tex = self.icon_tex.id();
        let (threads, io) = (self.threads, self.io_threads);
        page(ui, t!("Sobre", "About"), |ui| {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((tex, egui::Vec2::splat(64.0))));
                    ui.add_space(SP_M);
                    ui.vertical(|ui| {
                        ui.label(subtitle(build_info::APP_NAME));
                        ui.label(
                            body(tf!("Versão {}", "Version {}", build_info::APP_VERSION))
                                .color(accent().text),
                        );
                        ui.label(caption(tf!(
                            "Build de {}",
                            "Built on {}",
                            build_info::BUILD_DATE
                        )));
                    });
                });
            });
            ui.add_space(SP_S);
            card(ui, |ui| {
                kv_row(
                    ui,
                    "Interface",
                    &tf!(
                        "Rust + egui/eframe, padrão WinUI 3 (kit Fluent {v})",
                        "Rust + egui/eframe, WinUI 3 style (Fluent kit {v})",
                        v = fluent::KIT_VERSION
                    ),
                );
                kv_row(ui, t!("Compilador", "Compiler"), build_info::RUSTC_VERSION);
                kv_row(ui, t!("Alvo", "Target"), build_info::BUILD_TARGET);
                kv_row(ui, t!("Perfil", "Profile"), build_info::BUILD_PROFILE);
                kv_row(
                    ui,
                    "CPU",
                    &tf!(
                        "{threads} threads lógicas · E/S paralela até {io}",
                        "{threads} logical threads · parallel I/O up to {io}"
                    ),
                );
                kv_row(
                    ui,
                    t!("Alocador", "Allocator"),
                    crate::platform::tools::allocator_name(),
                );
                kv_row(
                    ui,
                    t!("Configuração", "Configuration"),
                    &self.ctrl.state.config_path.to_string_lossy(),
                );
                kv_row(ui, t!("Ícones", "Icons"), "Phosphor Icons (MIT)");
            });
            ui.add_space(SP_S);
            ui.label(caption(t!(
                "A versão e a data são carimbadas automaticamente a cada cargo build --release.",
                "The version and the date are stamped automatically on every cargo build --release."
            )));
        });
    }
}
