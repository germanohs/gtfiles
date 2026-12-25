//! Janela de Propriedades de arquivos, pastas e volumes.
mod data;
mod selection;
mod volume;

use eframe::egui::{self, Align, Color32, Layout, Margin, RichText, Stroke, Vec2};
use std::path::PathBuf;
use std::time::Duration;

use self::data::{FolderScan, Properties, Source};
use super::app::GtApp;
use super::background::Request;
use crate::build_info;
use crate::core::models::{format_integer, format_size};
use crate::core::operation_progress::CancelToken;
use crate::fluent::{self, icon as I};
use crate::platform::StorageVolume;

/// Tamanho inicial da janela de Propriedades; mais larga na aba Compartilhar.
const PROPS_SIZE: [f32; 2] = [460.0, 620.0];
const PROPS_SIZE_WIDE: [f32; 2] = [660.0, 680.0];
/// A janela cresce até esta fração da altura do monitor; além disso o conteúdo rola.
const PROPS_MONITOR_FRACTION: f32 = 0.9;
/// Altura máxima quando o tamanho do monitor não é conhecido.
const PROPS_MAX_H: f32 = 900.0;
const PROPS_MIN_SIZE: [f32; 2] = [360.0, 320.0];

/// Janela flutuante (Propriedades) com a moldura de superfície sobreposta do WinUI:
/// fundo base, contorno de superfície, raio 8 e a sombra de janela do tema.
fn window_frame(ctx: &egui::Context) -> egui::Frame {
    let p = fluent::pal();
    egui::Frame::NONE
        .fill(p.bg_base)
        .stroke(Stroke::new(1.0, p.stroke_surface))
        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
        .inner_margin(Margin::same(fluent::SP_XL as i8))
        .shadow(ctx.global_style().visuals.window_shadow)
}

/// Cabeçalho de janela/diálogo no estilo Fluent: título semibold à esquerda e botão fechar.
/// Retorna `true` quando o usuário clicou em fechar.
fn window_header(ui: &mut egui::Ui, title: &str) -> bool {
    let p = fluent::pal();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(fluent::semibold_font(17.0))
                .color(p.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if fluent::icon_button_small(ui, I::X, t!("Fechar (Esc)", "Close (Esc)"), 30.0)
                .clicked()
            {
                close = true;
            }
        });
    });
    ui.add_space(10.0);
    close
}

/// Faixa fixa com versão e data da build — exibida em TODA janela de Propriedades.
fn build_stamp(ui: &mut egui::Ui, icon_tex: &egui::TextureHandle) {
    let p = fluent::pal();
    egui::Frame::NONE
        .fill(fluent::fade(
            fluent::accent().fill,
            if p.dark { 0.10 } else { 0.06 },
        ))
        .stroke(Stroke::new(1.0, fluent::fade(fluent::accent().fill, 0.25)))
        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new((icon_tex.id(), Vec2::splat(22.0))));
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} v{}",
                            build_info::APP_NAME,
                            build_info::APP_VERSION
                        ))
                        .font(fluent::semibold_font(12.5))
                        .color(p.text),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Build {} · {} · {}",
                            build_info::BUILD_DATE,
                            build_info::BUILD_PROFILE,
                            build_info::RUSTC_VERSION
                        ))
                        .size(10.5)
                        .color(p.text_tertiary),
                    );
                });
            });
        });
}

pub struct PropertiesWindow {
    pub id: u64,
    pub open: bool,
    source: Option<Source>,
    metadata: Request<Properties>,
    scan: Option<FolderScan>,
    cancel: CancelToken,
    workers: usize,
    /// Aba atual (0 = Geral, 1 = Compartilhar).
    tab: usize,
    show_share_status: bool,
    share: Option<super::share::ShareForm>,
    /// Último ajuste automático do tamanho da janela: (aba larga?, altura do conteúdo).
    fit: Option<(bool, f32)>,
}

impl Drop for PropertiesWindow {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl PropertiesWindow {
    pub fn new(id: u64, paths: Vec<PathBuf>, workers: usize) -> Self {
        Self::with_source(id, Source::Selection(paths), workers)
    }

    pub fn new_volume(id: u64, volume: StorageVolume) -> Self {
        Self::with_source(id, Source::Volume(volume), 0)
    }

    fn with_source(id: u64, source: Source, workers: usize) -> Self {
        Self {
            id,
            source: Some(source),
            open: true,
            metadata: Request::Idle,
            scan: None,
            workers,
            cancel: CancelToken::new(),
            tab: 0,
            show_share_status: false,
            share: None,
            fit: None,
        }
    }

    /// A automação pode escolher a aba antes da chegada dos metadados.
    pub fn select_share_tab(&mut self, status: bool) {
        self.tab = 1;
        self.show_share_status = status;
    }

    pub fn is_running(&self) -> bool {
        self.source.is_some()
            || self.metadata.pending()
            || self.scan.as_ref().is_some_and(|scan| scan.job.pending())
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(source) = self.source.take() {
            let cancel = self.cancel.clone();
            if !cancel.is_cancelled() {
                self.metadata = Request::start(ctx, move || source.read(&cancel));
            }
        }
        if self.metadata.poll()
            && let Request::Done(Ok(props)) = &mut self.metadata
        {
            if props.share_path().is_none() {
                self.tab = 0;
            }
            if !props.dirs.is_empty() && !self.cancel.is_cancelled() {
                self.scan = Some(FolderScan::start(
                    ctx,
                    props,
                    self.workers,
                    self.cancel.clone(),
                ));
            }
        }
        if let Some(scan) = &mut self.scan {
            scan.poll();
        }
    }

    fn show(&mut self, ctx: &egui::Context, icon_tex: &egui::TextureHandle) -> Option<PathBuf> {
        self.poll(ctx);
        let title = match &self.metadata {
            Request::Done(Ok(props)) => props.title(),
            _ => t!("Propriedades", "Properties").to_owned(),
        };
        let window_id = self.id;
        let wide = self.tab == 1;
        // Janela própria do sistema: não bloqueia a janela principal e podem existir várias.
        let builder = egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_app_id(super::desktop::APP_ID)
            .with_inner_size(PROPS_SIZE)
            .with_min_inner_size(PROPS_MIN_SIZE);
        let mut navigate: Option<PathBuf> = None;
        let mut close = false;
        // Altura do conteúdo e altura máxima que cabe no monitor, medidas na janela do sistema.
        let mut measured: Option<(f32, f32)> = None;
        let mut body = |ui: &mut egui::Ui| {
            if let Some(folder) = self.body(ui) {
                navigate = Some(folder);
            }
            ui.add_space(10.0);
            build_stamp(ui, icon_tex);
        };
        let viewport_id = egui::ViewportId::from_hash_of(("gt-props", window_id));
        ctx.show_viewport_immediate(viewport_id, builder, |ui, class| {
            if class == egui::ViewportClass::EmbeddedWindow {
                // Plataforma sem várias janelas: volta a ser uma janela dentro da principal.
                egui::Window::new(title.clone())
                    .id(egui::Id::unique(("gt-props", window_id)))
                    .title_bar(false)
                    .frame(window_frame(ui.ctx()))
                    .default_width(PROPS_SIZE[0])
                    .min_width(if wide { PROPS_SIZE_WIDE[0] } else { 0.0 })
                    .resizable(true)
                    .collapsible(false)
                    .show(ui.ctx(), |ui| {
                        close |= window_header(ui, &title);
                        body(ui);
                    });
                return;
            }
            super::translate_clipboard_keys(ui.ctx());
            // Fechar pelo botão da janela, ou Esc quando nenhum diálogo ou campo está em uso.
            let free = ui.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none());
            if ui.input(|i| {
                i.viewport().close_requested() || (free && i.key_pressed(egui::Key::Escape))
            }) {
                close = true;
            }
            let panel = egui::Frame::NONE
                .fill(fluent::pal().bg_base)
                .inner_margin(Margin::same(fluent::SP_XL as i8));
            egui::CentralPanel::default().frame(panel).show(ui, |ui| {
                let out = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, &mut body);
                let max_h = ui
                    .input(|i| i.viewport().monitor_size)
                    .map_or(PROPS_MAX_H, |m| m.y * PROPS_MONITOR_FRACTION);
                measured = Some((out.content_size.y, max_h));
            });
        });
        if let Some((content_h, max_h)) = measured {
            self.fit_to_content(ctx, viewport_id, wide, content_h, max_h);
        }
        if self.is_running() || self.share.as_ref().is_some_and(|s| s.is_busy()) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.open &= !close;
        if !self.open {
            self.cancel.cancel();
        }
        navigate
    }

    /// Conteúdo da janela. Devolve a pasta que o usuário pediu para abrir.
    fn body(&mut self, ui: &mut egui::Ui) -> Option<PathBuf> {
        let props = match &self.metadata {
            Request::Done(Ok(props)) => props,
            Request::Done(Err(error)) => {
                fluent::info_bar(
                    ui,
                    fluent::Severity::Error,
                    t!(
                        "Não foi possível ler as propriedades",
                        "Could not read properties"
                    ),
                    error,
                    false,
                );
                return None;
            }
            _ => {
                ui.label(fluent::body(t!(
                    "Lendo propriedades…",
                    "Reading properties…"
                )));
                return None;
            }
        };
        let share_path = props.share_path();
        if share_path.is_some() {
            fluent::selector_bar(
                ui,
                &[t!("Geral", "General"), t!("Compartilhar", "Share")],
                &mut self.tab,
            );
            ui.add_space(12.0);
        }
        if let Some(form) = &mut self.share {
            form.poll(ui.ctx());
        }
        if let Some(path) = share_path
            && self.tab == 1
        {
            self.share
                .get_or_insert_with(|| {
                    super::share::ShareForm::load(ui.ctx(), path, self.show_share_status)
                })
                .ui(ui);
            return None;
        }
        match &props.volume {
            Some(volume) => volume::body(ui, volume),
            None => selection::body(ui, props, self.scan.as_ref(), self.workers, &self.cancel),
        }
        ui.add_space(10.0);
        path_buttons(ui, props)
    }

    /// Ajusta a janela ao conteúdo ao abrir e sempre que ele muda de altura (troca de aba,
    /// aviso que aparece, cálculo que termina). Entre uma mudança e outra, vale o tamanho
    /// que o usuário der à janela.
    fn fit_to_content(
        &mut self,
        ctx: &egui::Context,
        viewport_id: egui::ViewportId,
        wide: bool,
        content_h: f32,
        max_h: f32,
    ) {
        let fits = self
            .fit
            .is_some_and(|(w, h)| w == wide && (h - content_h).abs() <= 1.0);
        if self.metadata.pending() || fits {
            return;
        }
        self.fit = Some((wide, content_h));
        let width = if wide {
            PROPS_SIZE_WIDE[0]
        } else {
            PROPS_SIZE[0]
        };
        let height = (content_h + 2.0 * fluent::SP_XL)
            .ceil()
            .clamp(PROPS_MIN_SIZE[1], max_h.max(PROPS_MIN_SIZE[1]));
        ctx.send_viewport_cmd_to(
            viewport_id,
            egui::ViewportCommand::InnerSize(egui::vec2(width, height)),
        );
        ctx.request_repaint();
    }
}

/// Ícone grande, nome e tipo no topo da janela.
fn title_row(ui: &mut egui::Ui, icon: &str, color: Color32, title: &str, kind: &str) {
    ui.horizontal(|ui| {
        fluent::icon_badge(ui, icon, color, 52.0);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(title).font(fluent::semibold_font(16.0))).wrap());
            ui.label(
                RichText::new(kind)
                    .size(12.0)
                    .color(fluent::pal().text_tertiary),
            );
        });
    });
}

fn size_with_bytes(n: u64) -> String {
    format!("{}  ({} bytes)", format_size(n), format_integer(n))
}

/// Abrir a pasta e copiar o caminho. Devolve a pasta a abrir.
fn path_buttons(ui: &mut egui::Ui, props: &Properties) -> Option<PathBuf> {
    let mut navigate = None;
    ui.horizontal(|ui| {
        if let Some((path, is_directory)) = props.action_path() {
            let target = if is_directory {
                Some(path)
            } else {
                path.parent()
            };
            if let Some(t) = target
                && fluent::button(
                    ui,
                    fluent::BtnKind::Standard,
                    Some(I::FOLDER_OPEN),
                    if is_directory {
                        t!("Abrir pasta", "Open folder")
                    } else {
                        t!("Abrir local", "Open location")
                    },
                )
                .clicked()
            {
                navigate = Some(t.to_path_buf());
            }
            if fluent::button(
                ui,
                fluent::BtnKind::Standard,
                Some(I::CLIPBOARD_TEXT),
                t!("Copiar caminho", "Copy path"),
            )
            .clicked()
            {
                ui.ctx().copy_text(path.to_string_lossy().into_owned());
            }
        }
    });
    navigate
}

impl GtApp {
    pub fn open_properties(&mut self, paths: Vec<PathBuf>) {
        let id = self.next_window_id;
        self.next_window_id += 1;
        let target = if paths.is_empty() {
            vec![self.ctrl.state.active_tab().current_path.clone()]
        } else {
            paths
        };
        let workers = self.ctrl.state.settings.copy_scanners.max(self.io_threads);
        self.properties
            .push(PropertiesWindow::new(id, target, workers));
    }

    pub fn open_volume_properties(&mut self, volume: crate::platform::StorageVolume) {
        let id = self.next_window_id;
        self.next_window_id += 1;
        self.properties
            .push(PropertiesWindow::new_volume(id, volume));
    }

    pub(super) fn show_properties(&mut self, ctx: &egui::Context) {
        let mut nav = None;
        for w in &mut self.properties {
            if let Some(p) = w.show(ctx, &self.icon_tex) {
                nav = Some(p);
            }
        }
        self.properties.retain(|w| w.open);
        if let Some(p) = nav {
            self.navigate(p);
        }
    }
}

#[cfg(test)]
mod tests;
