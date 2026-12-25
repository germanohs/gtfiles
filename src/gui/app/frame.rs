//! Ciclo da janela: o que cada quadro faz, o pedido de fechar e a saída.
use eframe::egui;
use std::time::{Duration, Instant};

use super::{GtApp, ToastKind};
use crate::fluent::{self, icon as I};
use crate::gui::modals::Modal;
use crate::gui::pages::Page;

/// Largura do NavigationView aberto (rótulos curtos).
const NAV_W: f32 = 240.0;

impl eframe::App for GtApp {
    #[cfg(target_os = "macos")]
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Em uma sessão de teste do macOS, a janela pode ficar encoberta.
        if std::env::var_os("GT_SCREENSHOT").is_some()
            && ctx.input(|i| i.viewport().visible() == Some(false))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    #[cfg(target_os = "linux")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // O compositor passa a receber o botão no Wayland. Encerra o gesto do
        // egui fora da janela para que o próximo clique não herde o arrasto.
        if self.dragged_out
            && matches!(
                self.native_drag,
                crate::gui::native_drag::NativeDrag::Wayland(_)
            )
        {
            self.dragged_out = false;
            input.events.insert(
                0,
                egui::Event::PointerButton {
                    pos: egui::pos2(-1.0, -1.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            );
            input.events.insert(1, egui::Event::PointerGone);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_system_accent(ui.ctx());
        crate::fluent::begin(ui); // kit WinUI 3: sincroniza o tema e pinta a camada base
        let ctx = ui.ctx().clone();
        crate::gui::translate_clipboard_keys(&ctx);
        self.poll_drive(&ctx);
        self.pump_events(&ctx);
        if self.frame_no == 0 {
            self.apply_sidebar_start_state();
        }
        self.handle_dialog_outcomes();
        self.track_geometry(&ctx, false);
        if self.frame_no == 3 {
            self.fit_to_monitor(&ctx);
        }
        self.poll_disks();
        // Repaint periódico leve apenas para o hotplug e animações; eventos chegam via notificador.
        let busy = self.ctrl.state.is_loading
            || self.ctrl.state.has_running_operations()
            || self.properties.iter().any(|w| w.is_running());
        ctx.request_repaint_after(if busy {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(2)
        });

        if let Some(t) = self.search_debounce
            && t.elapsed() > Duration::from_millis(220)
        {
            self.search_debounce = None;
            self.apply_search_input();
        } else if self.search_debounce.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_confirmed {
            self.on_close_requested(&ctx);
        }
        self.type_automation_text(&ctx);
        self.handle_shortcuts(&ctx);
        let win_w = ctx.content_rect().width();
        self.navigation(ui);

        match self.page {
            Page::Explorer => self.explorer_page(ui, win_w),
            Page::Search => {
                fluent::content_layer(ui, |ui| self.search_page(ui));
            }
            Page::Drive => {
                fluent::content_layer(ui, |ui| self.drive_page(ui));
            }
            Page::Operations => {
                fluent::content_layer(ui, |ui| self.operations_page(ui));
            }
            Page::Settings => {
                fluent::content_layer(ui, |ui| self.settings_page(ui));
            }
            Page::About => {
                fluent::content_layer(ui, |ui| self.about_page(ui));
            }
        }

        self.finish_item_drag(&ctx);
        self.show_properties(&ctx);
        self.network_window(&ctx);
        self.show_modal(&ctx);
        self.handle_dropped_files(&ctx);
        self.paint_toasts(&ctx);
        self.frame_no += 1;
        self.automation(&ctx);
    }

    // O eframe só passa o contexto no backend OpenGL (Linux e macOS).
    fn on_exit(&mut self, #[cfg(not(windows))] _gl: Option<&eframe::glow::Context>) {
        #[cfg(target_os = "linux")]
        {
            // Libera os proxies antes de o eframe destruir o display.
            self.native_drag = crate::gui::native_drag::NativeDrag::Unavailable;
        }
        self.ctrl.state.cancel_all_operations();
        if let Some(c) = self.ctrl.state.nav_cancel.take() {
            c.cancel();
        }
        for w in &self.properties {
            w.cancel();
        }
        // Capturas automáticas não alteram as preferências/abas do usuário.
        if std::env::var_os("GT_SCREENSHOT").is_none() {
            self.remember_session();
            self.ctrl.state.save_settings();
        }
        // O processo termina logo após on_exit: espera a última gravação.
        self.ctrl.state.finish_settings_writer();
    }
}

impl GtApp {
    /// Mudanças na pasta aberta e nas unidades, a cada 2 segundos.
    fn poll_disks(&mut self) {
        if self.last_hotplug_poll.elapsed() <= Duration::from_secs(2) {
            return;
        }
        self.last_hotplug_poll = Instant::now();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.rename.is_none() && self.modal.is_none() && self.ctrl.directory_changed() {
            self.reload_keep_selection();
        }
        self.ctrl.poll_storage_hotplug();
    }

    /// Fechar com operações em andamento pede confirmação.
    fn on_close_requested(&mut self, ctx: &egui::Context) {
        if self.undo.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_after_edit = true;
            self.toast(
                t!(
                    "Aguardando o fim da edição…",
                    "Waiting for the edit to finish…"
                ),
                ToastKind::Info,
            );
        } else if self.ctrl.state.has_running_operations() || self.drive.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.modal = Some(Modal::ConfirmQuit);
        } else if std::env::var_os("GT_SCREENSHOT").is_none() {
            self.track_geometry(ctx, true);
            self.remember_session();
            self.ctrl.state.save_settings();
        }
    }

    /// NavigationView do WinUI 3, à esquerda da camada de conteúdo.
    fn navigation(&mut self, ui: &mut egui::Ui) {
        let running = self.ctrl.state.active_operation_count();
        let ops_label = if running > 0 {
            tf!("Operações ({running})", "Operations ({running})")
        } else {
            t!("Operações", "Operations").to_string()
        };
        let items = [
            fluent::NavItem {
                page: Page::Explorer,
                icon: fluent::icon::FOLDER,
                label: t!("Explorador", "Explorer"),
            },
            fluent::NavItem {
                page: Page::Search,
                icon: fluent::icon::MAGNIFYING_GLASS,
                label: t!("Pesquisa", "Search"),
            },
            fluent::NavItem {
                page: Page::Drive,
                icon: fluent::icon::UPLOAD_SIMPLE,
                label: if self.drive.busy() {
                    "Google Drive…"
                } else {
                    "Google Drive"
                },
            },
            fluent::NavItem {
                page: Page::Operations,
                icon: I::STACK,
                label: ops_label.as_str(),
            },
        ];
        let footer = [
            fluent::NavItem {
                page: Page::Settings,
                icon: fluent::icon::GEAR,
                label: t!("Configurações", "Settings"),
            },
            fluent::NavItem {
                page: Page::About,
                icon: fluent::icon::INFO,
                label: t!("Sobre", "About"),
            },
        ];
        fluent::nav_view(ui, &mut self.nav, NAV_W, &mut self.page, &items, &footer);
    }
}
