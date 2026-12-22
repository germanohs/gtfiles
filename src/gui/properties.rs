//! Propriedades de arquivos, pastas e volumes.
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke, Vec2};

use super::app::GtApp;
use super::background::Request;
use crate::app::folder_stats::{FolderScanState, FolderStatistics, FolderStatisticsService};
use crate::build_info;
use crate::core::models::{
    ExplorerItem, count_label, folder_display_name, format_datetime_full, format_elapsed_precise,
    format_integer, format_size,
};
use crate::core::operation_progress::CancelToken;
use crate::fluent;
use crate::fluent::icon as I;
use crate::platform::{StorageVolume, fs_ops, storage};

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

// ═════════════════════════════ Propriedades ═════════════════════════════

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

enum Source {
    Selection(Vec<PathBuf>),
    Volume(StorageVolume),
}

#[derive(Default)]
struct Properties {
    count: usize,
    item: Option<ExplorerItem>,
    files: u64,
    bytes: u64,
    dirs: Vec<PathBuf>,
    extra_props: Vec<(String, String)>,
    symlink_target: Option<String>,
    volume: Option<VolumeProps>,
    warning: Option<String>,
}

struct VolumeProps {
    volume: StorageVolume,
    space: Option<fs_ops::DiskSpace>,
}

impl Source {
    /// Executado fora da interface, inclusive para um único arquivo ou unidade.
    fn read(self, cancel: &CancelToken) -> Result<Properties, String> {
        let mut props = Properties::default();
        match self {
            Self::Volume(mut volume) => {
                if cancel.is_cancelled() {
                    return Ok(props);
                }
                storage::complete_volume(&mut volume);
                let mut space = None;
                if let Some(path) = &volume.mount_point
                    && !cancel.is_cancelled()
                {
                    space = fs_ops::disk_space(path).ok();
                }
                props.volume = Some(VolumeProps { volume, space });
            }
            Self::Selection(paths) => {
                props.count = paths.len();
                for path in paths {
                    if cancel.is_cancelled() {
                        return Ok(props);
                    }
                    let metadata = match std::fs::symlink_metadata(&path) {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            let message = || format!("{}: {error}", path.display());
                            if props.count == 1 {
                                return Err(message());
                            }
                            props.warning.get_or_insert_with(message);
                            continue;
                        }
                    };
                    let is_link = fs_ops::is_link_or_reparse(&metadata);
                    let is_dir = if props.count == 1 {
                        let item = ExplorerItem::from_metadata(
                            path.clone(),
                            folder_display_name(&path),
                            &metadata,
                        );
                        props.extra_props = fs_ops::extra_properties(&metadata, item.is_directory);
                        if item.is_symlink && !cancel.is_cancelled() {
                            props.symlink_target = std::fs::read_link(&path)
                                .ok()
                                .map(|t| t.to_string_lossy().into_owned());
                        }
                        let dir = item.is_directory;
                        props.item = Some(item);
                        dir
                    } else {
                        metadata.is_dir() || (is_link && path.is_dir())
                    };
                    if is_dir {
                        if !is_link {
                            props.dirs.push(path);
                        }
                    } else {
                        props.files += 1;
                        props.bytes = props.bytes.saturating_add(metadata.len());
                    }
                }
            }
        }
        Ok(props)
    }
}

impl Properties {
    fn title(&self) -> String {
        if let Some(v) = &self.volume {
            tf!(
                "Propriedades — {}",
                "Properties — {}",
                v.volume.display_name
            )
        } else if let Some(item) = &self.item {
            tf!("Propriedades — {}", "Properties — {}", item.name)
        } else {
            tf!(
                "Propriedades — {} itens",
                "Properties — {} items",
                self.count
            )
        }
    }

    fn share_path(&self) -> Option<&std::path::Path> {
        self.item
            .as_ref()
            .filter(|item| {
                crate::platform::samba::AVAILABLE && item.is_directory && !item.is_symlink
            })
            .map(|item| item.full_path.as_path())
    }

    fn action_path(&self) -> Option<(&std::path::Path, bool)> {
        if let Some(v) = &self.volume {
            v.volume.mount_point.as_deref().map(|p| (p, true))
        } else {
            self.item
                .as_ref()
                .map(|it| (it.full_path.as_path(), it.is_directory))
        }
    }
}

/// Progresso intermediário e resultado ficam na janela que iniciou a varredura.
/// Fechar a janela descarta seus canais e cancela a leitura das demais pastas.
struct FolderScan {
    job: Request<()>,
    progress: Receiver<FolderStatistics>,
    latest: Option<FolderStatistics>,
}

impl FolderScan {
    fn start(
        ctx: &egui::Context,
        props: &mut Properties,
        workers: usize,
        cancel: CancelToken,
    ) -> Self {
        let dirs = std::mem::take(&mut props.dirs);
        let (files, bytes) = (props.files, props.bytes);
        let (tx, progress) = mpsc::channel();
        let viewport = ctx.viewport_id();
        let repaint = ctx.clone();
        let job = Request::start(ctx, move || {
            FolderStatisticsService::scan_roots(
                dirs,
                workers,
                cancel,
                1,
                Some(move |mut stats: FolderStatistics| {
                    stats.files += files;
                    stats.bytes = stats.bytes.saturating_add(bytes);
                    if tx.send(stats).is_ok() {
                        repaint.request_repaint_of(viewport);
                    }
                }),
            );
            Ok(())
        });
        Self {
            job,
            progress,
            latest: None,
        }
    }

    fn poll(&mut self) {
        if !self.job.pending() {
            return;
        }
        self.job.poll();
        if let Some(stats) = self.progress.try_iter().last() {
            self.latest = Some(stats);
        }
    }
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
        let p = fluent::pal();
        let mut open = self.open;
        let mut navigate: Option<PathBuf> = None;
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
        let frame = window_frame(ctx);
        let mut close_requested = false;
        // Altura do conteúdo e altura máxima que cabe no monitor, medidas na janela do sistema.
        let mut measured: Option<(f32, f32)> = None;
        // Conteúdo da janela; `native` = janela do sistema (o título e o fechar são dela).
        let mut body = |ui: &mut egui::Ui, native: bool| {
            if !native && window_header(ui, &title) {
                open = false;
            }
            let Request::Done(Ok(props)) = &self.metadata else {
                if let Request::Done(Err(error)) = &self.metadata {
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
                } else {
                    ui.label(fluent::body(t!(
                        "Lendo propriedades…",
                        "Reading properties…"
                    )));
                }
                ui.add_space(10.0);
                build_stamp(ui, icon_tex);
                return;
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
            } else {
                if let Some(v) = &props.volume {
                    volume_body(ui, v);
                } else {
                    let stats = self.scan.as_ref().and_then(|scan| scan.latest.as_ref());
                    let scan_error = self.scan.as_ref().and_then(|scan| match &scan.job {
                        Request::Done(Err(error)) => Some(error),
                        _ => None,
                    });
                    if let Some(warning) = &props.warning {
                        fluent::info_bar(
                            ui,
                            fluent::Severity::Warning,
                            t!("Totais parciais", "Partial totals"),
                            warning,
                            false,
                        );
                    }
                    if let Some(it) = &props.item {
                        let (icon, color) = fluent::item_icon(it);
                        ui.horizontal(|ui| {
                            fluent::icon_badge(ui, icon, color, 52.0);
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&it.name).font(fluent::semibold_font(16.0)),
                                    )
                                    .wrap(),
                                );
                                ui.label(
                                    RichText::new(it.type_label())
                                        .size(12.0)
                                        .color(p.text_tertiary),
                                );
                            });
                        });
                    } else {
                        ui.horizontal(|ui| {
                            fluent::icon_badge(ui, I::STACK, fluent::accent().fill, 52.0);
                            ui.label(
                                RichText::new(tf!(
                                    "{} itens selecionados",
                                    "{} items selected",
                                    props.count
                                ))
                                .font(fluent::semibold_font(16.0)),
                            );
                        });
                    }
                    ui.add_space(10.0);
                    fluent::card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(it) = &props.item {
                            fluent::kv_row(ui, t!("Local", "Location"), &it.location());
                        }
                        let (files, folders, bytes) = match stats {
                            Some(s) => (s.files, s.folders, s.bytes),
                            None => (props.files, 0, props.bytes),
                        };
                        if let Some(error) = scan_error {
                            ui.colored_label(p.caution, error);
                        } else {
                            fluent::kv_row(
                                ui,
                                t!("Tamanho", "Size"),
                                &format!(
                                    "{}  ({} bytes)",
                                    format_size(bytes),
                                    format_integer(bytes)
                                ),
                            );
                        }
                        if self.scan.is_some() && scan_error.is_none() {
                            let files =
                                count_label(files, t!("arquivo", "file"), t!("arquivos", "files"));
                            let folders = count_label(
                                folders,
                                t!("pasta", "folder"),
                                t!("pastas", "folders"),
                            );
                            fluent::kv_row(
                                ui,
                                t!("Conteúdo", "Contents"),
                                &format!("{files} · {folders}"),
                            );
                        }
                        if let Some(it) = &props.item {
                            fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
                            fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
                            fluent::kv_row(
                                ui,
                                t!("Acessado", "Accessed"),
                                &format_datetime_full(it.accessed),
                            );
                            for (label, value) in &props.extra_props {
                                fluent::kv_row(ui, label, value);
                            }
                            if let Some(t) = &props.symlink_target {
                                fluent::kv_row(ui, t!("Aponta para", "Points to"), t);
                            }
                        }
                    });
                    if self.scan.is_some() && scan_error.is_none() {
                        ui.add_space(10.0);
                        fluent::card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let running = stats.is_none_or(|s| s.state == FolderScanState::Reading);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(tf!(
                                        "{}  Cálculo paralelo",
                                        "{}  Parallel calculation",
                                        I::CPU
                                    ))
                                    .font(fluent::semibold_font(13.0)),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (txt, col) = match stats.map(|s| s.state) {
                                        Some(FolderScanState::Completed) => {
                                            (t!("Concluído", "Completed"), p.success)
                                        }
                                        Some(FolderScanState::Cancelled) => (
                                            t!("Cancelado (parcial)", "Canceled (partial)"),
                                            p.caution,
                                        ),
                                        _ => (t!("Lendo…", "Reading…"), fluent::accent().fill),
                                    };
                                    fluent::tag(ui, txt, col);
                                });
                            });
                            ui.add_space(4.0);
                            {
                                let w = ui.available_width();
                                fluent::progress_bar(ui, if running { None } else { Some(1.0) }, w)
                            };
                            ui.add_space(6.0);
                            if let Some(s) = stats {
                                let secs = s.elapsed.as_secs_f64().max(0.001);
                                let rate = (s.files + s.folders) as f64 / secs;
                                fluent::kv_row(
                                    ui,
                                    t!("Tempo", "Time"),
                                    &format_elapsed_precise(s.elapsed),
                                );
                                fluent::kv_row(
                                    ui,
                                    t!("Velocidade", "Speed"),
                                    &tf!("{} itens/s", "{} items/s", format_integer(rate as u64)),
                                );
                                fluent::kv_row(
                                    ui,
                                    "Threads",
                                    &tf!("até {} workers", "up to {} workers", self.workers),
                                );
                                if s.skipped_links > 0 {
                                    fluent::kv_row(
                                        ui,
                                        t!("Ignorados", "Skipped"),
                                        &count_label(
                                            s.skipped_links,
                                            t!("link ou montagem", "link or mount"),
                                            t!("links ou montagens", "links or mounts"),
                                        ),
                                    );
                                }
                                if s.errors > 0 {
                                    fluent::kv_row(
                                        ui,
                                        t!("Sem acesso", "No access"),
                                        &format_integer(s.errors),
                                    );
                                    for e in s.error_samples.iter().take(4) {
                                        ui.label(
                                            RichText::new(e).size(11.0).color(p.text_tertiary),
                                        );
                                    }
                                }
                                if running {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&s.current_folder)
                                                .size(11.0)
                                                .color(p.text_tertiary),
                                        )
                                        .truncate(),
                                    );
                                }
                            }
                            if running
                                && fluent::button(
                                    ui,
                                    fluent::BtnKind::Standard,
                                    Some(I::STOP),
                                    t!("Parar cálculo", "Stop calculation"),
                                )
                                .clicked()
                            {
                                self.cancel.cancel();
                            }
                        });
                    }
                }
                ui.add_space(10.0);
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
                    .frame(frame)
                    .default_width(PROPS_SIZE[0])
                    .min_width(if wide { PROPS_SIZE_WIDE[0] } else { 0.0 })
                    .resizable(true)
                    .collapsible(false)
                    .show(ui.ctx(), |ui| body(ui, false));
                return;
            }
            super::translate_clipboard_keys(ui.ctx());
            // Fechar pelo botão da janela, ou Esc quando nenhum diálogo ou campo está em uso.
            let free = ui.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none());
            if ui.input(|i| {
                i.viewport().close_requested() || (free && i.key_pressed(egui::Key::Escape))
            }) {
                close_requested = true;
            }
            let panel = egui::Frame::NONE
                .fill(fluent::pal().bg_base)
                .inner_margin(Margin::same(fluent::SP_XL as i8));
            egui::CentralPanel::default().frame(panel).show(ui, |ui| {
                let out = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| body(ui, true));
                let max_h = ui
                    .input(|i| i.viewport().monitor_size)
                    .map_or(PROPS_MAX_H, |m| m.y * PROPS_MONITOR_FRACTION);
                measured = Some((out.content_size.y, max_h));
            });
        });
        if close_requested {
            open = false;
        }
        // Ajusta a janela ao conteúdo ao abrir e sempre que ele muda de altura (troca de aba,
        // aviso que aparece, cálculo que termina). Entre uma mudança e outra, vale o tamanho
        // que o usuário der à janela.
        if !self.metadata.pending()
            && let Some((content_h, max_h)) = measured
            && self
                .fit
                .is_none_or(|(w, h)| w != wide || (h - content_h).abs() > 1.0)
        {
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
        if self.is_running() || self.share.as_ref().is_some_and(|s| s.is_busy()) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.open = open;
        if !open {
            self.cancel.cancel();
        }
        navigate
    }
}

fn volume_body(ui: &mut egui::Ui, v: &VolumeProps) {
    let p = fluent::pal();
    let vol = &v.volume;
    let icon = super::controls::volume_icon(vol);
    let kind = if vol.is_removable {
        t!("Unidade removível", "Removable drive")
    } else {
        t!("Disco local", "Local disk")
    };
    let fs = if vol.fs_type.is_empty() {
        String::new()
    } else {
        format!(" · {}", vol.fs_type)
    };
    ui.horizontal(|ui| {
        fluent::icon_badge(ui, icon, fluent::accent().fill, 52.0);
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&vol.display_name).font(fluent::semibold_font(16.0)),
                )
                .wrap(),
            );
            ui.label(
                RichText::new(format!("{kind}{fs}"))
                    .size(12.0)
                    .color(p.text_tertiary),
            );
        });
    });
    ui.add_space(10.0);
    fluent::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        match &v.space {
            Some(sp) if sp.total > 0 => {
                let used = sp.used();
                let frac = used as f64 / sp.total as f64;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t!("Espaço em disco", "Disk space"))
                            .font(fluent::semibold_font(13.0)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let col = if frac >= 0.9 {
                            p.critical
                        } else {
                            fluent::accent().text
                        };
                        fluent::tag(ui, &tf!("{:.0}% usado", "{:.0}% used", frac * 100.0), col);
                    });
                });
                ui.add_space(8.0);
                let w = ui.available_width();
                fluent::usage_bar(ui, frac as f32, w);
                ui.add_space(10.0);
                let used_col = if frac >= 0.9 {
                    p.critical
                } else {
                    fluent::accent().fill
                };
                let bytes = |n: u64| format!("{}  ({} bytes)", format_size(n), format_integer(n));
                fluent::legend_row(ui, used_col, t!("Usado", "Used"), &bytes(used));
                fluent::legend_row(
                    ui,
                    p.control_strong_disabled,
                    t!("Livre", "Free"),
                    &bytes(sp.available),
                );
                if sp.free > sp.available {
                    fluent::kv_row(
                        ui,
                        t!("Reservado (root)", "Reserved (root)"),
                        &format_size(sp.free - sp.available),
                    );
                }
                fluent::divider(ui);
                fluent::kv_row(ui, t!("Capacidade", "Capacity"), &bytes(sp.total));
            }
            _ => {
                if vol.size_bytes > 0 {
                    fluent::kv_row(
                        ui,
                        t!("Tamanho", "Size"),
                        &format!(
                            "{}  ({} bytes)",
                            format_size(vol.size_bytes),
                            format_integer(vol.size_bytes)
                        ),
                    );
                }
                let msg = if vol.is_mounted() {
                    t!(
                        "Não foi possível ler o espaço livre desta unidade.",
                        "Could not read the free space of this drive."
                    )
                } else {
                    t!(
                        "Monte a unidade para ver o espaço usado e livre.",
                        "Mount the drive to see the used and free space."
                    )
                };
                ui.label(RichText::new(msg).size(12.0).color(p.text_secondary));
            }
        }
    });
    ui.add_space(10.0);
    fluent::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !vol.fs_type.is_empty() {
            fluent::kv_row(ui, t!("Sistema de arquivos", "File system"), &vol.fs_type);
        }
        if let Some(d) = &vol.device_path {
            fluent::kv_row(ui, t!("Dispositivo", "Device"), &d.to_string_lossy());
        }
        if let Some(d) = &vol.parent_disk {
            fluent::kv_row(ui, t!("Disco", "Disk"), &d.to_string_lossy());
        }
        if vol.size_bytes > 0 && v.space.is_some() {
            fluent::kv_row(
                ui,
                t!("Partição", "Partition"),
                &format_size(vol.size_bytes),
            );
        }
        fluent::kv_row(
            ui,
            t!("Montada em", "Mounted at"),
            &vol.mount_point
                .as_ref()
                .map(|m| m.to_string_lossy().into_owned())
                .unwrap_or_else(|| t!("Não montada", "Not mounted").into()),
        );
        if vol.is_encrypted {
            fluent::kv_row(ui, t!("Criptografia", "Encryption"), "LUKS");
        }
    });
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
mod tests {
    use super::*;
    use std::{fs, time::Instant};

    fn finish(window: &mut PropertiesWindow) {
        let ctx = egui::Context::default();
        let limit = Instant::now() + Duration::from_secs(5);
        while window.is_running() {
            window.poll(&ctx);
            assert!(Instant::now() < limit, "a janela ainda aguarda a leitura");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn loaded(window: &PropertiesWindow) -> &Properties {
        let Request::Done(Ok(props)) = &window.metadata else {
            panic!("faltam os metadados");
        };
        props
    }

    #[test]
    fn arquivo_criado_depois_de_abrir_a_janela_entra_na_leitura() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("teste.txt");
        let mut window = PropertiesWindow::new(1, vec![path.clone()], 2);
        assert!(matches!(window.metadata, Request::Idle));
        fs::write(&path, b"abc").unwrap();
        finish(&mut window);
        let props = loaded(&window);
        assert_eq!(props.action_path(), Some((path.as_path(), false)));
        assert_eq!((props.files, props.bytes), (1, 3));
        assert!(window.scan.is_none());

        fs::remove_file(&path).unwrap();
        let mut second = PropertiesWindow::new(2, vec![path], 2);
        finish(&mut second);
        assert!(matches!(second.metadata, Request::Done(Err(_))));
        assert_eq!(loaded(&window).bytes, 3);
    }

    #[test]
    fn totais_da_selecao_somam_avulsos_e_subpastas_e_avisam_sobre_falhas() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pasta");
        let file = dir.path().join("arquivo");
        fs::create_dir_all(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/outro"), b"123").unwrap();
        fs::write(&file, b"45").unwrap();
        let mut window =
            PropertiesWindow::new(1, vec![folder, file, dir.path().join("ausente")], 2);
        finish(&mut window);
        let props = loaded(&window);
        assert_eq!(props.count, 3);
        assert!(props.warning.as_ref().unwrap().contains("ausente"));
        let stats = window.scan.as_ref().unwrap().latest.as_ref().unwrap();
        assert_eq!(stats.state, FolderScanState::Completed);
        assert_eq!((stats.files, stats.folders, stats.bytes), (2, 1, 5));
    }

    #[test]
    fn aba_de_compartilhamento_aguarda_os_metadados_e_fechar_cancela() {
        let dir = tempfile::tempdir().unwrap();
        let mut window = PropertiesWindow::new(1, vec![dir.path().to_owned()], 2);
        window.select_share_tab(true);
        finish(&mut window);
        assert_eq!(window.tab, usize::from(crate::platform::samba::AVAILABLE));
        assert!(window.show_share_status);
        let cancel = window.cancel.clone();
        drop(window);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn fechar_antes_da_resposta_descarta_o_resultado_sem_esperar() {
        let (tx, rx) = mpsc::channel();
        let mut window = PropertiesWindow::new(1, Vec::new(), 2);
        window.source = None;
        window.metadata = Request::Pending(rx);
        let cancel = window.cancel.clone();
        window.poll(&egui::Context::default());
        assert!(window.is_running());
        drop(window);
        assert!(cancel.is_cancelled());
        assert!(tx.send(Ok(Properties::default())).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn link_de_pasta_exibe_destino_sem_varrer_ou_compartilhar() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("atalho");
        std::os::unix::fs::symlink(".", &link).unwrap();
        let mut window = PropertiesWindow::new(1, vec![link], 2);
        window.select_share_tab(false);
        finish(&mut window);
        assert_eq!(loaded(&window).symlink_target.as_deref(), Some("."));
        assert!(window.scan.is_none());
        assert_eq!(window.tab, 0);
    }

    #[test]
    fn volume_montado_consulta_espaco_sem_varrer_pastas() {
        let dir = tempfile::tempdir().unwrap();
        let volume = StorageVolume {
            display_name: "Teste".into(),
            short_label: "Teste".into(),
            device_path: None,
            parent_disk: None,
            mount_point: Some(dir.path().to_owned()),
            fs_type: "teste".into(),
            size_bytes: 0,
            is_removable: false,
            is_system_root: false,
            is_encrypted: false,
            tooltip: String::new(),
        };
        let mut window = PropertiesWindow::new_volume(1, volume);
        assert!(matches!(window.metadata, Request::Idle));
        finish(&mut window);
        let props = loaded(&window);
        assert!(props.volume.as_ref().unwrap().space.is_some());
        assert!(window.scan.is_none());
        assert_eq!(props.action_path(), Some((dir.path(), true)));
    }
}
