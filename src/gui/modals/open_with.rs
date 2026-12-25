//! "Abrir com…": aplicativos instalados para o arquivo.
use eframe::egui;
use std::path::PathBuf;

use crate::core::models::folder_display_name;
use crate::fluent::*;
use crate::gui::app::{GtApp, ToastKind};
use crate::gui::background::Request;
use crate::platform::types::InstalledApp;

pub struct OpenWith {
    path: PathBuf,
    apps: Request<Vec<InstalledApp>>,
    filter: String,
    /// Posições em `apps` que passam pelo filtro.
    visible: Vec<usize>,
}

impl OpenWith {
    pub(super) fn new(ctx: &egui::Context, path: PathBuf) -> Self {
        let file = path.clone();
        let apps = Request::start(ctx, move || {
            Ok(crate::platform::desktop::list_apps_for_file(&file))
        });
        Self {
            path,
            apps,
            filter: String::new(),
            visible: Vec::new(),
        }
    }

    /// Filtro e lista de aplicativos. Devolve o escolhido.
    fn app_list(&mut self, ui: &mut egui::Ui) -> Option<InstalledApp> {
        let changed = search_box(
            ui,
            &mut self.filter,
            t!("Filtrar aplicativos", "Filter applications"),
            f32::INFINITY,
        )
        .changed();
        let received = self.apps.poll();
        let apps = match &self.apps {
            Request::Done(Ok(list)) => list,
            Request::Done(Err(error)) => {
                info_bar(
                    ui,
                    Severity::Error,
                    t!(
                        "Não foi possível listar aplicativos",
                        "Could not list applications"
                    ),
                    error,
                    false,
                );
                return None;
            }
            _ => {
                ui.label(body(t!("Carregando aplicativos…", "Loading applications…")));
                return None;
            }
        };
        let visible = &mut self.visible;
        if received || changed {
            visible.clear();
            let query = self.filter.to_lowercase();
            visible.extend(
                (0..apps.len())
                    .filter(|&i| query.is_empty() || apps[i].name.to_lowercase().contains(&query)),
            );
        }
        if visible.is_empty() {
            ui.label(body(t!(
                "Nenhum aplicativo encontrado.",
                "No applications found."
            )));
        }
        let mut chosen = None;
        egui::ScrollArea::vertical().max_height(300.0).show_rows(
            ui,
            LIST_ITEM_H,
            visible.len(),
            |ui, range| {
                for &i in &visible[range] {
                    let app = &apps[i];
                    let resp = list_item(ui, false, Some(icon::APP_WINDOW), &app.name);
                    let resp = match &app.description {
                        Some(d) => tooltip(resp, d),
                        None => resp,
                    };
                    if resp.clicked() {
                        chosen = Some(app.clone());
                    }
                }
            },
        );
        chosen
    }
}

impl GtApp {
    pub(super) fn show_open_with(&mut self, ctx: &egui::Context, dialog: &mut OpenWith) -> bool {
        let title = tf!(
            "Abrir “{}” com…",
            "Open “{}” with…",
            folder_display_name(&dialog.path)
        );
        let mut launch: Option<InstalledApp> = None;
        let r = content_dialog(
            ctx,
            &title,
            None,
            Some(t!("Diálogo do sistema", "System dialog")),
            t!("Fechar", "Close"),
            DialogResult::Close,
            |ui| launch = dialog.app_list(ui),
        );
        let path = &dialog.path;
        if let Some(app) = launch {
            if let Err(e) = crate::platform::desktop::launch_app_with_file(&app, path) {
                self.toast(
                    tf!(
                        "Falha ao abrir com {}: {e}",
                        "Failed to open with {}: {e}",
                        app.name
                    ),
                    ToastKind::Error,
                );
            }
            return false;
        }
        match r {
            Some(DialogResult::Secondary) => {
                let _ = crate::platform::desktop::open_with_system_dialog(path);
                false
            }
            Some(_) => false,
            None => true,
        }
    }
}
