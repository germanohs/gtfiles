//! Janelas secundárias: Propriedades (com versão/data da build), Pesquisa avançada, Resultados,
//! Operações, Rede, Preferências e Sobre.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Align, Layout, Margin, RichText, Stroke, Vec2};

use crate::fluent;
use super::app::GtApp;
use super::icons as I;
use crate::app::folder_stats::{FolderScanState, FolderStatistics, FolderStatisticsService};
use crate::build_info;
use crate::core::models::{
    folder_display_name, format_datetime_full, format_elapsed_precise, format_integer,
    format_size, ExplorerItem,
};
use crate::core::network_models::{
    DiscoveredHost, NetworkBookmark, NetworkConnectRequest, NetworkProtocol, NetworkShare,
};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode, SearchRequest,
};
use crate::core::settings::{
    ExplorerSettings, ThemeMode,
};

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
        ui.label(RichText::new(title).font(fluent::semibold_font(17.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if fluent::icon_button_small(ui, I::X, t!("Fechar (Esc)", "Close (Esc)"), 30.0).clicked() {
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
        .fill(fluent::fade(fluent::accent().fill, if p.dark { 0.10 } else { 0.06 }))
        .stroke(Stroke::new(1.0, fluent::fade(fluent::accent().fill, 0.25)))
        .corner_radius(fluent::cr(fluent::RADIUS_OVERLAY))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new((icon_tex.id(), Vec2::splat(22.0))));
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("{} v{}", build_info::APP_NAME, build_info::APP_VERSION)).font(fluent::semibold_font(12.5)).color(p.text));
                    ui.label(RichText::new(format!("Build {} · {} · {}", build_info::BUILD_DATE, build_info::BUILD_PROFILE, build_info::RUSTC_VERSION)).size(10.5).color(p.text_tertiary));
                });
            });
        });
}

// ═════════════════════════════ Propriedades ═════════════════════════════

pub struct PropertiesWindow {
    pub id: u64,
    pub paths: Vec<PathBuf>,
    pub open: bool,
    items: Vec<ExplorerItem>,
    stats: Arc<Mutex<Option<FolderStatistics>>>,
    cancel: CancelToken,
    workers: usize,
    has_dirs: bool,
    /// Propriedades de uma unidade/partição (painel "Este computador"): mostra capacidade,
    /// usado e livre em vez de varrer o disco inteiro.
    volume: Option<VolumeProps>,
    /// Aba atual (0 = Geral, 1 = Compartilhar) e o formulário de compartilhamento (carregado
    /// ao abrir a aba).
    tab: usize,
    share: Option<super::share::ShareForm>,
    /// Último ajuste automático do tamanho da janela: (aba larga?, altura do conteúdo).
    fit: Option<(bool, f32)>,
}

struct VolumeProps {
    volume: crate::platform::StorageVolume,
    space: Option<crate::platform::fs_ops::DiskSpace>,
}

impl PropertiesWindow {
    pub fn new(id: u64, paths: Vec<PathBuf>, workers: usize) -> Self {
        let items: Vec<ExplorerItem> = paths.iter().filter_map(|p| ExplorerItem::from_path(p).ok()).collect();
        let has_dirs = items.iter().any(|i| i.is_directory && !i.is_symlink);
        let mut w = Self {
            id,
            paths,
            open: true,
            items,
            stats: Arc::new(Mutex::new(None)),
            cancel: CancelToken::new(),
            workers,
            has_dirs,
            volume: None,
            tab: 0,
            share: None,
            fit: None,
        };
        if w.has_dirs {
            w.start_scan();
        }
        w
    }

    /// Abre a aba Compartilhar (automação de capturas). `status` abre também o status do Samba.
    pub fn select_share_tab(&mut self, status: bool) {
        self.tab = 1;
        if let Some(it) = self.items.first() {
            let mut f = super::share::ShareForm::load(&it.full_path);
            if status {
                f.open_status();
            }
            self.share = Some(f);
        }
    }

    /// Propriedades de uma unidade ou partição: capacidade e espaço livre via `statvfs`
    /// (instantâneo), sem varrer o conteúdo.
    pub fn new_volume(id: u64, volume: crate::platform::StorageVolume) -> Self {
        let mut volume = volume;
        // A entrada da raiz vem com tipo "root" e sem dispositivo: completa pelo /proc/mounts.
        if let Some(mp) = volume.mount_point.clone()
            && (volume.fs_type.is_empty() || volume.fs_type == "root" || volume.device_path.is_none())
            && let Some((dev, fs)) = mount_entry(&mp)
        {
            if volume.fs_type.is_empty() || volume.fs_type == "root" {
                volume.fs_type = fs;
            }
            if volume.device_path.is_none() && dev.starts_with("/dev/") {
                volume.device_path = Some(PathBuf::from(dev));
            }
        }
        let paths: Vec<PathBuf> = volume.mount_point.iter().cloned().collect();
        let items: Vec<ExplorerItem> = paths.iter().filter_map(|p| ExplorerItem::from_path(p).ok()).collect();
        let space = volume.mount_point.as_deref().and_then(|m| crate::platform::fs_ops::disk_space(m).ok());
        Self {
            id,
            paths,
            open: true,
            items,
            stats: Arc::new(Mutex::new(None)),
            cancel: CancelToken::new(),
            workers: 0,
            has_dirs: false,
            volume: Some(VolumeProps { volume, space }),
            tab: 0,
            share: None,
            fit: None,
        }
    }

    /// Varredura multithread de TODAS as pastas selecionadas ao mesmo tempo (uma thread
    /// coordenadora por raiz, cada uma com N workers); resultados somados ao vivo.
    fn start_scan(&mut self) {
        let dirs: Vec<PathBuf> = self.items.iter().filter(|i| i.is_directory && !i.is_symlink).map(|i| i.full_path.clone()).collect();
        let extra_files: u64 = self.items.iter().filter(|i| !i.is_directory).count() as u64;
        let extra_bytes: u64 = self.items.iter().filter(|i| !i.is_directory).map(|i| i.size).sum();
        let slot = Arc::clone(&self.stats);
        let cancel = self.cancel.clone();
        let workers = self.workers;
        std::thread::Builder::new()
            .name("gt-props".into())
            .spawn(move || {
                let partials: Arc<Mutex<Vec<Option<FolderStatistics>>>> = Arc::new(Mutex::new(vec![None; dirs.len()]));
                let merge = {
                    let partials = Arc::clone(&partials);
                    let slot = Arc::clone(&slot);
                    move || {
                        let parts = partials.lock().unwrap();
                        let mut acc: Option<FolderStatistics> = None;
                        for s in parts.iter().flatten() {
                            match acc.as_mut() {
                                None => acc = Some(s.clone()),
                                Some(a) => {
                                    a.files += s.files;
                                    a.folders += s.folders;
                                    a.bytes += s.bytes;
                                    a.skipped_links += s.skipped_links;
                                    a.errors += s.errors;
                                    a.elapsed = a.elapsed.max(s.elapsed);
                                    if s.state == FolderScanState::Reading {
                                        a.state = FolderScanState::Reading;
                                        a.current_folder = s.current_folder.clone();
                                    }
                                    if a.error_samples.len() < 12 {
                                        a.error_samples.extend(s.error_samples.iter().take(12 - a.error_samples.len()).cloned());
                                    }
                                }
                            }
                        }
                        if let Some(a) = acc.as_mut()
                            && parts.iter().any(|p| p.is_none())
                        {
                            a.state = FolderScanState::Reading;
                        }
                        if let Some(mut a) = acc {
                            a.files += extra_files;
                            a.bytes += extra_bytes;
                            *slot.lock().unwrap() = Some(a);
                        }
                    }
                };
                std::thread::scope(|s| {
                    for (i, dir) in dirs.iter().enumerate() {
                        let partials = Arc::clone(&partials);
                        let merge = merge.clone();
                        let cancel = cancel.clone();
                        s.spawn(move || {
                            let partials2 = Arc::clone(&partials);
                            let merge2 = merge.clone();
                            let res = FolderStatisticsService::scan(dir, workers, cancel, 1, Some(move |st: FolderStatistics| {
                                partials2.lock().unwrap()[i] = Some(st);
                                merge2();
                            }));
                            partials.lock().unwrap()[i] = Some(res);
                            merge();
                        });
                    }
                });
            })
            .ok();
    }

    pub fn is_running(&self) -> bool {
        self.has_dirs
            && self
                .stats
                .lock()
                .map(|s| s.as_ref().is_none_or(|st| st.state == FolderScanState::Reading))
                .unwrap_or(false)
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    fn show(&mut self, ctx: &egui::Context, icon_tex: &egui::TextureHandle) -> Option<PathBuf> {
        let p = fluent::pal();
        let mut open = self.open;
        let mut navigate: Option<PathBuf> = None;
        let title = if let Some(v) = &self.volume {
            tf!("Propriedades — {}", "Properties — {}", v.volume.display_name)
        } else if self.items.len() == 1 {
            tf!("Propriedades — {}", "Properties — {}", self.items[0].name)
        } else {
            tf!("Propriedades — {} itens", "Properties — {} items", self.items.len())
        };
        let __t: String = (title).to_string();
        let window_id = self.id;
        let wide = self.tab == 1;
        // Janela própria do sistema: não bloqueia a janela principal e podem existir várias.
        let builder = egui::ViewportBuilder::default()
            .with_title(__t.clone())
            .with_app_id(super::desktop::APP_ID)
            .with_inner_size(PROPS_SIZE)
            .with_min_inner_size(PROPS_MIN_SIZE);
        let frame = window_frame(ctx);
        let mut close_requested = false;
        // Altura do conteúdo e altura máxima que cabe no monitor, medidas na janela do sistema.
        let mut measured: Option<(f32, f32)> = None;
        // Conteúdo da janela; `native` = janela do sistema (o título e o fechar são dela).
        let mut body = |ui: &mut egui::Ui, native: bool| {
                if !native && window_header(ui, &__t) {
                    open = false;
                }
                let can_share = self.volume.is_none() && self.items.len() == 1 && self.items[0].is_directory && !self.items[0].is_symlink;
                if can_share {
                    fluent::selector_bar(ui, &[t!("Geral", "General"), t!("Compartilhar", "Share")], &mut self.tab);
                    ui.add_space(12.0);
                }
                if can_share && self.tab == 1 {
                    let path = self.items[0].full_path.clone();
                    self.share.get_or_insert_with(|| super::share::ShareForm::load(&path)).ui(ui);
                } else {
                if let Some(v) = &self.volume {
                    volume_body(ui, v);
                } else {
                let stats = self.stats.lock().unwrap().clone();
                if self.items.len() == 1 {
                    let it = &self.items[0];
                    let (icon, color) = fluent::item_icon(it);
                    ui.horizontal(|ui| {
                        fluent::icon_badge(ui, icon, color, 52.0);
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(RichText::new(&it.name).font(fluent::semibold_font(16.0))).wrap());
                            ui.label(RichText::new(it.type_label()).size(12.0).color(p.text_tertiary));
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        fluent::icon_badge(ui, I::STACK, fluent::accent().fill, 52.0);
                        ui.label(RichText::new(tf!("{} itens selecionados", "{} items selected", self.items.len())).font(fluent::semibold_font(16.0)));
                    });
                }
                ui.add_space(10.0);
                fluent::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if self.items.len() == 1 {
                        let it = &self.items[0];
                        fluent::kv_row(ui, t!("Local", "Location"), &it.location());
                    }
                    let (files, folders, bytes) = match &stats {
                        Some(s) => (s.files, s.folders, s.bytes),
                        None => (
                            self.items.iter().filter(|i| !i.is_directory).count() as u64,
                            0,
                            self.items.iter().filter(|i| !i.is_directory).map(|i| i.size).sum(),
                        ),
                    };
                    fluent::kv_row(ui, t!("Tamanho", "Size"), &format!("{}  ({} bytes)", format_size(bytes), format_integer(bytes)));
                    if self.has_dirs {
                        fluent::kv_row(ui, t!("Conteúdo", "Contents"), &tf!("{} arquivos · {} pastas", "{} files · {} folders", format_integer(files), format_integer(folders)));
                    }
                    if self.items.len() == 1 {
                        let it = &self.items[0];
                        fluent::kv_row(ui, t!("Criado", "Created"), &it.created_full());
                        fluent::kv_row(ui, t!("Modificado", "Modified"), &it.modified_full());
                        fluent::kv_row(ui, t!("Acessado", "Accessed"), &format_datetime_full(it.accessed));
                        if let Ok(meta) = std::fs::symlink_metadata(&it.full_path) {
                            let mode = crate::platform::fs_ops::file_mode(&meta);
                            fluent::kv_row(ui, t!("Permissões", "Permissions"), &format!("{}  ({:o})", mode_string(mode, it.is_directory), mode & 0o7777));
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::MetadataExt;
                                fluent::kv_row(ui, t!("Dono (uid:gid)", "Owner (uid:gid)"), &format!("{}:{}", meta.uid(), meta.gid()));
                                if !it.is_directory {
                                    fluent::kv_row(ui, t!("Em disco", "Size on disk"), &format_size(meta.blocks() * 512));
                                }
                                fluent::kv_row(ui, "Inode", &tf!("{} · dispositivo {}", "{} · device {}", meta.ino(), meta.dev()));
                            }
                        }
                        if it.is_symlink
                            && let Ok(t) = std::fs::read_link(&it.full_path)
                        {
                            fluent::kv_row(ui, t!("Aponta para", "Points to"), &t.to_string_lossy());
                        }
                    }
                });
                if self.has_dirs {
                    ui.add_space(10.0);
                    fluent::card_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let running = stats.as_ref().is_none_or(|s| s.state == FolderScanState::Reading);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tf!("{}  Cálculo paralelo", "{}  Parallel calculation", I::CPU)).font(fluent::semibold_font(13.0)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (txt, col) = match stats.as_ref().map(|s| s.state) {
                                    Some(FolderScanState::Completed) => (t!("Concluído", "Completed"), p.success),
                                    Some(FolderScanState::Cancelled) => (t!("Cancelado (parcial)", "Canceled (partial)"), p.caution),
                                    _ => (t!("Lendo…", "Reading…"), fluent::accent().fill),
                                };
                                fluent::tag(ui, txt, col);
                            });
                        });
                        ui.add_space(4.0);
                        { let w = ui.available_width(); fluent::progress_bar(ui, if running { None } else { Some(1.0) }, w) };
                        ui.add_space(6.0);
                        if let Some(s) = &stats {
                            let secs = s.elapsed.as_secs_f64().max(0.001);
                            let rate = (s.files + s.folders) as f64 / secs;
                            fluent::kv_row(ui, t!("Tempo", "Time"), &format_elapsed_precise(s.elapsed));
                            fluent::kv_row(ui, t!("Velocidade", "Speed"), &tf!("{} itens/s", "{} items/s", format_integer(rate as u64)));
                            fluent::kv_row(ui, "Threads", &tf!("{} workers por pasta", "{} workers per folder", self.workers));
                            if s.skipped_links > 0 {
                                fluent::kv_row(ui, t!("Links ignorados", "Links skipped"), &format_integer(s.skipped_links));
                            }
                            if s.errors > 0 {
                                fluent::kv_row(ui, t!("Sem acesso", "No access"), &format_integer(s.errors));
                                for e in s.error_samples.iter().take(4) {
                                    ui.label(RichText::new(e).size(11.0).color(p.text_tertiary));
                                }
                            }
                            if running {
                                ui.add(egui::Label::new(RichText::new(&s.current_folder).size(11.0).color(p.text_tertiary)).truncate());
                            }
                        }
                        if running && fluent::button(ui, fluent::BtnKind::Standard, Some(I::STOP), t!("Parar cálculo", "Stop calculation")).clicked() {
                            self.cancel.cancel();
                        }
                    });
                }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.items.len() == 1 {
                        let it = &self.items[0];
                        let target = if it.is_directory { Some(it.full_path.clone()) } else { it.full_path.parent().map(|p| p.to_path_buf()) };
                        if let Some(t) = target
                            && fluent::button(ui, fluent::BtnKind::Standard, Some(I::FOLDER_OPEN), if it.is_directory { t!("Abrir pasta", "Open folder") } else { t!("Abrir local", "Open location") }).clicked()
                        {
                            navigate = Some(t);
                        }
                        if fluent::button(ui, fluent::BtnKind::Standard, Some(I::CLIPBOARD_TEXT), t!("Copiar caminho", "Copy path")).clicked() {
                            ui.ctx().copy_text(it.full_path.to_string_lossy().into_owned());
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
                egui::Window::new(__t.clone())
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
            // Fechar pelo botão da janela, ou Esc quando nenhum diálogo ou campo está em uso.
            let free = ui.memory(|m| m.focused().is_none() && m.top_modal_layer().is_none());
            if ui.input(|i| i.viewport().close_requested() || (free && i.key_pressed(egui::Key::Escape))) {
                close_requested = true;
            }
            let panel = egui::Frame::NONE.fill(fluent::pal().bg_base).inner_margin(Margin::same(fluent::SP_XL as i8));
            egui::CentralPanel::default().frame(panel).show(ui, |ui| {
                let out = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| body(ui, true));
                let max_h = ui.input(|i| i.viewport().monitor_size).map_or(PROPS_MAX_H, |m| m.y * PROPS_MONITOR_FRACTION);
                measured = Some((out.content_size.y, max_h));
            });
        });
        if close_requested {
            open = false;
        }
        // Ajusta a janela ao conteúdo ao abrir e sempre que ele muda de altura (troca de aba,
        // aviso que aparece, cálculo que termina). Entre uma mudança e outra, vale o tamanho
        // que o usuário der à janela.
        if let Some((content_h, max_h)) = measured
            && self.fit.is_none_or(|(w, h)| w != wide || (h - content_h).abs() > 1.0)
        {
            self.fit = Some((wide, content_h));
            let width = if wide { PROPS_SIZE_WIDE[0] } else { PROPS_SIZE[0] };
            let height = (content_h + 2.0 * fluent::SP_XL).ceil().clamp(PROPS_MIN_SIZE[1], max_h.max(PROPS_MIN_SIZE[1]));
            ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::InnerSize(egui::vec2(width, height)));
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

/// (dispositivo, tipo) da última montagem em `mount_point`, lido de /proc/mounts.
fn mount_entry(mount_point: &std::path::Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string("/proc/mounts").ok()?;
    let want = mount_point.to_string_lossy();
    text.lines().rev().find_map(|l| {
        let mut f = l.split_whitespace();
        let (dev, mp, fs) = (f.next()?, f.next()?, f.next()?);
        // /proc/mounts escapa espaços como \040.
        (mp.replace("\\040", " ") == want).then(|| (dev.to_string(), fs.to_string()))
    })
}

fn volume_body(ui: &mut egui::Ui, v: &VolumeProps) {
    let p = fluent::pal();
    let vol = &v.volume;
    let icon = if vol.is_encrypted {
        I::LOCK
    } else if vol.is_removable {
        I::USB
    } else {
        I::HARD_DRIVE
    };
    let kind = if vol.is_removable { t!("Unidade removível", "Removable drive") } else { t!("Disco local", "Local disk") };
    let fs = if vol.fs_type.is_empty() { String::new() } else { format!(" · {}", vol.fs_type) };
    ui.horizontal(|ui| {
        fluent::icon_badge(ui, icon, fluent::accent().fill, 52.0);
        ui.vertical(|ui| {
            ui.add(egui::Label::new(RichText::new(&vol.display_name).font(fluent::semibold_font(16.0))).wrap());
            ui.label(RichText::new(format!("{kind}{fs}")).size(12.0).color(p.text_tertiary));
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
                    ui.label(RichText::new(t!("Espaço em disco", "Disk space")).font(fluent::semibold_font(13.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let col = if frac >= 0.9 { p.critical } else { fluent::accent().text };
                        fluent::tag(ui, &tf!("{:.0}% usado", "{:.0}% used", frac * 100.0), col);
                    });
                });
                ui.add_space(8.0);
                let w = ui.available_width();
                fluent::usage_bar(ui, frac as f32, w);
                ui.add_space(10.0);
                let used_col = if frac >= 0.9 { p.critical } else { fluent::accent().fill };
                let bytes = |n: u64| format!("{}  ({} bytes)", format_size(n), format_integer(n));
                fluent::legend_row(ui, used_col, t!("Usado", "Used"), &bytes(used));
                fluent::legend_row(ui, p.control_strong_disabled, t!("Livre", "Free"), &bytes(sp.available));
                if sp.free > sp.available {
                    fluent::kv_row(ui, t!("Reservado (root)", "Reserved (root)"), &format_size(sp.free - sp.available));
                }
                fluent::divider(ui);
                fluent::kv_row(ui, t!("Capacidade", "Capacity"), &bytes(sp.total));
            }
            _ => {
                if vol.size_bytes > 0 {
                    fluent::kv_row(ui, t!("Tamanho", "Size"), &format!("{}  ({} bytes)", format_size(vol.size_bytes), format_integer(vol.size_bytes)));
                }
                let msg = if vol.is_mounted() {
                    t!("Não foi possível ler o espaço livre desta unidade.", "Could not read the free space of this drive.")
                } else {
                    t!("Monte a unidade para ver o espaço usado e livre.", "Mount the drive to see the used and free space.")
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
            fluent::kv_row(ui, t!("Partição", "Partition"), &format_size(vol.size_bytes));
        }
        fluent::kv_row(
            ui,
            t!("Montada em", "Mounted at"),
            &vol.mount_point.as_ref().map(|m| m.to_string_lossy().into_owned()).unwrap_or_else(|| t!("Não montada", "Not mounted").into()),
        );
        if vol.is_encrypted {
            fluent::kv_row(ui, t!("Criptografia", "Encryption"), "LUKS");
        }
    });
}

fn mode_string(mode: u32, dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if dir { 'd' } else { '-' });
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}

// ═════════════════════════════ Pesquisa avançada ═════════════════════════════

pub struct AdvancedSearchForm {
    pub name: String,
    pub name_mode: FileNameSearchMode,
    pub contents: String,
    pub contents_mode: ContentSearchMode,
    pub encoding: ContentEncoding,
    pub workers: usize,
    pub match_case: bool,
    pub whole_word: bool,
    pub subfolders: bool,
    pub hidden: bool,
    pub documents: bool,
    pub dates: [String; 6],
    pub error: Option<String>,
}

impl Default for AdvancedSearchForm {
    fn default() -> Self {
        let d = SearchRequest::default();
        Self {
            name: String::new(),
            name_mode: FileNameSearchMode::Wildcards,
            contents: String::new(),
            contents_mode: ContentSearchMode::Literal,
            encoding: ContentEncoding::Automatic,
            workers: d.content_workers,
            match_case: false,
            whole_word: false,
            subfolders: true,
            hidden: false,
            documents: false,
            dates: Default::default(),
            error: None,
        }
    }
}

fn parse_date(raw: &str, label: &str) -> Result<Option<jiff::civil::Date>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    jiff::civil::Date::strptime("%d/%m/%Y", raw)
        .or_else(|_| jiff::civil::Date::strptime("%Y-%m-%d", raw))
        .map(Some)
        .map_err(|_| tf!("Data {label} inválida: \"{raw}\". Use dd/mm/aaaa (ex.: 31/12/2025).", "Invalid {label} date: \"{raw}\". Use dd/mm/yyyy (e.g. 31/12/2025)."))
}

impl AdvancedSearchForm {
    pub(crate) fn to_request(&self) -> Result<SearchRequest, String> {
        let range = |a: usize, la: &str, lb: &str| -> Result<DateRange, String> {
            Ok(DateRange::new(parse_date(&self.dates[a], la)?, parse_date(&self.dates[a + 1], lb)?))
        };
        let modified = range(0, t!("de modificação (de)", "modified (from)"), t!("de modificação (até)", "modified (to)"))?;
        let created = range(2, t!("de criação (de)", "created (from)"), t!("de criação (até)", "created (to)"))?;
        let accessed = range(4, t!("de acesso (de)", "accessed (from)"), t!("de acesso (até)", "accessed (to)"))?;
        Ok(SearchRequest {
            name_query: self.name.clone(),
            name_mode: self.name_mode,
            contents_query: self.contents.clone(),
            contents_mode: self.contents_mode,
            content_encoding: self.encoding,
            content_workers: self.workers,
            match_case: self.match_case,
            whole_word: self.whole_word,
            search_subfolders: self.subfolders,
            show_hidden: self.hidden,
            search_documents: self.documents,
            modified: modified.validate(t!("de modificação", "modified")).map_err(|e| e.0)?,
            created: created.validate(t!("de criação", "created")).map_err(|e| e.0)?,
            last_accessed: accessed.validate(t!("de acesso", "accessed")).map_err(|e| e.0)?,
        })
    }
}

// ═════════════════════════════ Preferências ═════════════════════════════

pub struct PrefsDraft {
    pub theme: ThemeMode,
    pub row_height: i32,
    pub copy_scanners: usize,
    pub copy_workers: usize,
    pub delete_scanners: usize,
    pub delete_workers: usize,
    pub refresh: u64,
    pub search_subfolders: bool,
    pub config_location: crate::core::settings::ConfigLocation,
    pub config_dir: String,
    pub start_closed: Vec<String>,
    pub window_use_x11: bool,
}

impl PrefsDraft {
    pub fn from_settings(s: &ExplorerSettings) -> Self {
        Self {
            theme: s.theme_mode,
            row_height: s.file_row_height,
            copy_scanners: s.copy_scanners,
            copy_workers: s.copy_workers,
            delete_scanners: s.delete_scanners,
            delete_workers: s.delete_workers,
            refresh: s.refresh_interval_seconds,
            search_subfolders: s.search_subfolders,
            config_location: s.config_location,
            config_dir: s.config_dir.clone().unwrap_or_default(),
            start_closed: s.start_closed.clone(),
            window_use_x11: s.window_use_x11,
        }
    }
}


// ═════════════════════════════ Rede ═════════════════════════════

pub struct NetworkForm {
    pub name: String,
    pub protocol: NetworkProtocol,
    pub host: String,
    pub port: String,
    pub share: String,
    pub user: String,
    pub password: String,
    pub domain: String,
    pub kernel_cifs: bool,
    pub save: bool,
    pub error: Option<String>,
    discovery: Arc<Mutex<Option<Vec<DiscoveredHost>>>>,
    discovering: bool,
    shares: Arc<Mutex<Option<Result<Vec<NetworkShare>, String>>>>,
    listing: bool,
}

impl Default for NetworkForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            protocol: NetworkProtocol::Smb,
            host: String::new(),
            port: String::new(),
            share: String::new(),
            user: String::new(),
            password: String::new(),
            domain: String::new(),
            kernel_cifs: false,
            save: true,
            error: None,
            discovery: Arc::new(Mutex::new(None)),
            discovering: false,
            shares: Arc::new(Mutex::new(None)),
            listing: false,
        }
    }
}

impl NetworkForm {
    pub fn from_request(r: &NetworkConnectRequest) -> Self {
        Self {
            protocol: r.protocol,
            host: r.host.clone(),
            port: r.port.map(|p| p.to_string()).unwrap_or_default(),
            share: r.share_or_path.clone(),
            user: r.username.clone().unwrap_or_default(),
            password: r.password.clone().unwrap_or_default(),
            domain: r.domain.clone().unwrap_or_default(),
            kernel_cifs: r.prefer_kernel_cifs,
            save: false,
            ..Default::default()
        }
    }

    pub fn from_bookmark(b: &NetworkBookmark) -> Self {
        Self {
            name: b.name.clone(),
            protocol: b.protocol,
            host: b.host.clone(),
            port: b.port.map(|p| p.to_string()).unwrap_or_default(),
            share: b.share_or_path.clone(),
            user: b.username.clone().unwrap_or_default(),
            domain: b.domain.clone().unwrap_or_default(),
            kernel_cifs: b.prefer_kernel_cifs,
            save: true,
            ..Default::default()
        }
    }

    fn opt(s: &str) -> Option<String> {
        let t = s.trim();
        (!t.is_empty()).then(|| t.to_string())
    }

    fn request(&self) -> Result<NetworkConnectRequest, String> {
        if self.host.trim().is_empty() {
            return Err(t!("Informe o servidor (nome ou IP).", "Enter the server (name or IP).").into());
        }
        let port = if self.port.trim().is_empty() {
            None
        } else {
            Some(self.port.trim().parse::<u16>().map_err(|_| t!("Porta inválida.", "Invalid port.").to_string())?)
        };
        for (label, v) in [(t!("Usuário", "Username"), &self.user), (t!("Domínio", "Domain"), &self.domain)] {
            crate::core::network_models::validate_credential_value(label, v)?;
        }
        Ok(NetworkConnectRequest {
            protocol: self.protocol,
            host: self.host.trim().to_string(),
            port,
            share_or_path: self.share.trim().to_string(),
            username: Self::opt(&self.user),
            password: (!self.password.is_empty()).then(|| self.password.clone()),
            domain: Self::opt(&self.domain),
            prefer_kernel_cifs: self.kernel_cifs,
        })
    }

    fn bookmark(&self) -> NetworkBookmark {
        let name = if self.name.trim().is_empty() {
            if self.share.trim().is_empty() { self.host.trim().to_string() } else { tf!("{} em {}", "{} on {}", self.share.trim().trim_matches('/'), self.host.trim()) }
        } else {
            self.name.trim().to_string()
        };
        NetworkBookmark {
            name,
            protocol: self.protocol,
            host: self.host.trim().to_string(),
            port: self.port.trim().parse().ok(),
            share_or_path: self.share.trim().to_string(),
            username: Self::opt(&self.user),
            domain: Self::opt(&self.domain),
            prefer_kernel_cifs: self.kernel_cifs,
        }
    }
}

// ═════════════════════════════ Exibição ═════════════════════════════

pub(crate) fn fmt_rate(bps: f64) -> String {
    if bps <= 0.0 {
        return "—".into();
    }
    format!("{}/s", format_size(bps as u64))
}

pub(crate) fn fmt_eta(remaining: u64, bps: f64) -> String {
    if bps < 1.0 || remaining == 0 {
        return "—".into();
    }
    let secs = (remaining as f64 / bps) as u64;
    if secs >= 3600 {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

impl GtApp {
    pub fn show_windows(&mut self, ctx: &egui::Context) {
        // Propriedades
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

        if self.network.is_some() {
            self.network_window(ctx);
        }
    }

    /// "Conectar a servidor" como ContentDialog do WinUI 3.
    fn network_window(&mut self, ctx: &egui::Context) {
        use crate::fluent::{self as fl, *};
        const FIELD_W: f32 = 340.0;
        const PORT_W: f32 = 96.0;
        let mut connect: Option<(NetworkConnectRequest, Option<NetworkBookmark>)> = None;
        let f = self.network.as_mut().unwrap();
        let r = content_dialog(ctx, t!("Conectar a servidor", "Connect to server"), Some(t!("Conectar", "Connect")), None, t!("Cancelar", "Cancel"), DialogResult::Primary, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(body(t!("Protocolo", "Protocol")));
                    let labels: Vec<&str> = NetworkProtocol::ALL.iter().map(|p| p.label()).collect();
                    let mut i = NetworkProtocol::ALL.iter().position(|p| *p == f.protocol).unwrap_or(0);
                    if combo_box(ui, "proto", &mut i, &labels, 240.0) {
                        f.protocol = NetworkProtocol::ALL[i];
                    }
                });
                ui.vertical(|ui| {
                    ui.label(body(t!("Porta", "Port")));
                    text_box(ui, &mut f.port, t!("padrão", "default"), PORT_W);
                });
            });
            ui.label(body(t!("Servidor", "Server")));
            text_box(ui, &mut f.host, t!("Nome, IP ou smb://servidor/pasta", "Name, IP or smb://server/folder"), FIELD_W);
            ui.label(body(if f.protocol == NetworkProtocol::Smb { t!("Compartilhamento", "Share") } else { t!("Caminho", "Path") }));
            text_box(ui, &mut f.share, if f.protocol == NetworkProtocol::Smb { t!("ex.: Publico", "e.g. Public") } else { t!("ex.: /home/usuario", "e.g. /home/user") }, FIELD_W);
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.label(body(t!("Usuário", "Username")));
                    text_box(ui, &mut f.user, t!("Opcional", "Optional"), 200.0);
                });
                ui.vertical(|ui| {
                    ui.label(body(t!("Senha", "Password")));
                    text_field(ui, egui::TextEdit::singleline(&mut f.password).password(true).hint_text(t!("Não é salva em disco", "Not saved to disk")).desired_width(200.0));
                });
            });
            if f.protocol == NetworkProtocol::Smb {
                ui.label(body(t!("Domínio", "Domain")));
                text_box(ui, &mut f.domain, t!("Opcional (ex.: WORKGROUP)", "Optional (e.g. WORKGROUP)"), FIELD_W);
                checkbox(ui, &mut f.kernel_cifs, t!("Preferir a montagem CIFS do kernel (mais rápida)", "Prefer the kernel CIFS mount (faster)"));
            }
            checkbox(ui, &mut f.save, t!("Salvar atalho na barra lateral", "Save shortcut in the sidebar"));
            if f.save {
                text_box(ui, &mut f.name, t!("Nome do atalho", "Shortcut name"), FIELD_W);
            }
            if let Some(e) = &f.error {
                ui.label(RichText::new(e).color(fl::pal().critical));
            }
            divider(ui);
            ui.horizontal_wrapped(|ui| {
                if enabled_if(ui, !f.discovering, |ui| button(ui, BtnKind::Standard, Some(icon::GLOBE), t!("Descobrir na rede local", "Discover on the local network"))).clicked() {
                    f.discovering = true;
                    let slot = Arc::clone(&f.discovery);
                    let ctx2 = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let hosts = crate::platform::network::discover_network_hosts();
                        *slot.lock().unwrap() = Some(hosts);
                        ctx2.request_repaint();
                    });
                }
                if f.protocol == NetworkProtocol::Smb
                    && enabled_if(ui, !f.listing && !f.host.trim().is_empty(), |ui| button(ui, BtnKind::Standard, Some(icon::FOLDER_OPEN), t!("Listar compartilhamentos", "List shares"))).clicked()
                {
                    f.listing = true;
                    let slot = Arc::clone(&f.shares);
                    let (h, u, pw, d) = (f.host.clone(), NetworkForm::opt(&f.user), (!f.password.is_empty()).then(|| f.password.clone()), NetworkForm::opt(&f.domain));
                    let ctx2 = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let r = crate::platform::network::list_smb_shares(&h, u.as_deref(), pw.as_deref(), d.as_deref());
                        *slot.lock().unwrap() = Some(r);
                        ctx2.request_repaint();
                    });
                }
                if f.discovering || f.listing {
                    progress_ring(ui, None, 20.0);
                }
            });
            if let Some(hosts) = f.discovery.lock().unwrap().clone() {
                f.discovering = false;
                if hosts.is_empty() {
                    ui.label(caption(t!("Nenhum computador encontrado (avahi-browse / nmblookup).", "No computers found (avahi-browse / nmblookup).")));
                }
                egui::ScrollArea::vertical().id_salt("hosts").max_height(120.0).show(ui, |ui| {
                    for h in &hosts {
                        let protos = h.protocols.iter().map(|p| p.short_badge()).collect::<Vec<_>>().join(" · ");
                        if list_item(ui, false, Some(I::COMPUTER_TOWER), &format!("{}   {}   {}", h.display_name, h.address, protos)).clicked() {
                            f.host = if h.hostname.is_empty() { h.address.clone() } else { h.hostname.clone() };
                            if let Some(pr) = h.protocols.first() {
                                f.protocol = *pr;
                            }
                        }
                    }
                });
            }
            let shares_res = f.shares.lock().unwrap().clone();
            if let Some(res) = shares_res {
                f.listing = false;
                match res {
                    Ok(list) => {
                        egui::ScrollArea::vertical().id_salt("shares").max_height(120.0).show(ui, |ui| {
                            for s in list {
                                if list_item(ui, false, Some(I::SHARE_NETWORK), &format!("{}   {}", s.name, s.comment)).clicked() {
                                    f.share = s.name.clone();
                                }
                            }
                        });
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).color(fl::pal().critical));
                    }
                }
            }
            ui.label(caption(t!("Usa KIO-FUSE, GVFS, CIFS/NFS do kernel ou sshfs — o melhor disponível.", "Uses KIO-FUSE, GVFS, kernel CIFS/NFS or sshfs — the best available.")));
        });
        let mut close = false;
        match r {
            Some(DialogResult::Primary) => match f.request() {
                Ok(req) => {
                    let bm = f.save.then(|| f.bookmark());
                    connect = Some((req, bm));
                }
                Err(e) => f.error = Some(e),
            },
            Some(_) => close = true,
            None => {}
        }
        if let Some((req, bm)) = connect {
            if let Some(bm) = bm {
                self.ctrl.save_network_bookmark(bm);
            }
            self.ctrl.connect_network(req);
            close = true;
        }
        if close {
            self.network = None;
        }
    }
}

#[allow(dead_code)]
fn _keep(_: &str) -> String {
    folder_display_name(std::path::Path::new(""))
}
