//! Arrastar e soltar interno, como no Windows Explorer: arrasta os itens selecionados da lista
//! para uma pasta (na lista, na árvore/locais laterais ou na barra de caminho). Move quando a
//! origem e o destino estão no mesmo sistema de arquivos e copia quando não estão; Ctrl força
//! copiar e Shift força mover. A operação em si é a mesma de colar (`GtApp::transfer`).
use eframe::egui::{self, Align2, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::app::{GtApp, ToastKind, Transfer};
use super::pages::Page;
use crate::fluent;
use crate::platform::fs_ops::same_filesystem;

/// Distância da etiqueta flutuante até o cursor.
const LABEL_OFFSET: Vec2 = Vec2::new(fluent::SP_L, fluent::SP_XL);

/// Arrasto de itens em andamento.
pub struct ItemDrag {
    paths: Vec<PathBuf>,
    /// Destino válido sob o cursor neste frame (registrado por `drop_target`).
    hover: Option<PathBuf>,
    /// O cursor está sobre uma pasta que não pode receber os itens.
    blocked: bool,
    /// Último destino consultado e se ele fica no mesmo sistema de arquivos da origem.
    same_fs: Option<(PathBuf, bool)>,
}

impl ItemDrag {
    /// A pasta pode receber os itens? Não, se for um deles ou estiver dentro de um deles, nem
    /// se todos já estiverem nela.
    fn accepts(&self, target: &Path) -> bool {
        !self.paths.iter().any(|p| target.starts_with(p))
            && !self.paths.iter().all(|p| p.parent() == Some(target))
    }

    fn default_kind(&mut self, target: &Path) -> Transfer {
        let same = match &self.same_fs {
            Some((t, same)) if t == target => *same,
            _ => {
                let same = self
                    .paths
                    .first()
                    .is_none_or(|src| same_filesystem(src, target));
                self.same_fs = Some((target.to_path_buf(), same));
                same
            }
        };
        if same { Transfer::Move } else { Transfer::Copy }
    }
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl GtApp {
    pub(super) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            if self.page == Page::Drive {
                // Um arquivo de conexão nunca deve entrar na seleção de backup
                // quando o usuário o solta sobre o assistente do Google.
                if self.drive.busy() {
                    self.toast(
                        t!(
                            "Aguarde a operação e solte os arquivos novamente.",
                            "Wait for the operation to finish and drop the files again."
                        ),
                        ToastKind::Info,
                    );
                } else {
                    self.drive.drop_files(dropped);
                }
            } else {
                let target = &self.ctrl.state.active_tab().current_path;
                if !dropped.iter().all(|p| p.parent() == Some(target.as_path())) {
                    self.import_paths(dropped, target.clone(), false);
                }
            }
        }
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            self.paint_drop_hint(ctx);
        }
    }

    /// Aviso sobre a janela enquanto arquivos de outro programa estão sendo arrastados.
    fn paint_drop_hint(&self, ctx: &egui::Context) {
        let drive = self.page == Page::Drive;
        let text = if drive && self.drive.busy() {
            t!(
                "Aguarde a operação terminar",
                "Wait for the operation to finish"
            )
            .to_string()
        } else if drive && self.drive.configuring() {
            t!(
                "Solte o JSON para conectar ao Google",
                "Drop the JSON file to connect to Google"
            )
            .to_string()
        } else if drive {
            t!("Solte para adicionar ao backup", "Drop to add to backup").to_string()
        } else {
            tf!(
                "Solte para copiar para {}",
                "Drop to copy to {}",
                crate::core::models::folder_display_name(
                    &self.ctrl.state.active_tab().current_path
                )
            )
        };
        let p = fluent::pal();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("gt-drop"),
        ));
        let r = ctx.content_rect().shrink(10.0);
        painter.rect(
            r,
            fluent::cr(fluent::RADIUS_OVERLAY),
            fluent::fade(fluent::accent().fill, 0.10),
            Stroke::new(2.0, fluent::accent().fill),
            StrokeKind::Inside,
        );
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(20.0),
            p.text,
        );
    }

    /// Começa a arrastar a linha `row` da lista. Se ela faz parte da seleção, vai a seleção
    /// inteira; se não faz, a seleção passa a ser só ela.
    pub fn begin_item_drag(&mut self, row: usize) {
        let Some(&idx) = self.ctrl.state.visible.get(row) else {
            return;
        };
        if !self.selected.contains(&idx) {
            self.select_row(row, false, false);
        }
        self.begin_path_drag(self.selected_paths());
    }

    pub fn begin_path_drag(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.rename = None;
        self.band = None;
        self.drag = Some(ItemDrag {
            paths,
            hover: None,
            blocked: false,
            same_fs: None,
        });
    }

    pub fn item_drag_active(&self) -> bool {
        self.drag.is_some()
    }

    pub fn cancel_item_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Declara `rect` como a área de uma pasta que pode receber os itens arrastados. Chame em
    /// todo frame, para cada pasta desenhada. Devolve `true` (e pinta o destaque) quando o
    /// cursor está sobre ela e o destino é válido.
    pub(super) fn drop_target(
        drag: &mut Option<ItemDrag>,
        ui: &egui::Ui,
        rect: Rect,
        path: &Path,
    ) -> bool {
        let Some(drag) = drag.as_mut() else {
            return false;
        };
        let Some(pos) = ui.ctx().pointer_latest_pos() else {
            return false;
        };
        if !rect.contains(pos) || !ui.clip_rect().contains(pos) {
            return false;
        }
        if !drag.accepts(path) {
            drag.blocked = true;
            return false;
        }
        drag.hover = Some(path.to_path_buf());
        ui.painter().rect(
            rect,
            fluent::cr(fluent::RADIUS_CONTROL),
            fluent::pal().subtle,
            Stroke::new(1.0, fluent::accent().fill),
            StrokeKind::Inside,
        );
        true
    }

    /// Fim do frame: cursor e etiqueta do arrasto e, ao soltar o botão, a cópia ou movimentação.
    pub fn finish_item_drag(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        self.native_drag.pump(ctx);
        self.watch_drag_out(ctx);
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let (down, mods, pos) = ctx.input(|i| {
            (
                i.pointer.primary_down(),
                i.modifiers,
                i.pointer.latest_pos(),
            )
        });
        let hover = drag.hover.take();
        let blocked = std::mem::take(&mut drag.blocked);
        let kind = hover.as_deref().map(|target| {
            if mods.command || (cfg!(target_os = "macos") && mods.alt) {
                Transfer::Copy
            } else if mods.shift {
                Transfer::Move
            } else {
                drag.default_kind(target)
            }
        });
        // Saiu da janela com o botão apertado: onde o sistema sabe continuar o arrasto até outro
        // programa, ele assume e o arrasto interno acaba aqui.
        if down && pos.is_none_or(|p| !ctx.content_rect().contains(p)) {
            #[cfg(windows)]
            let started = super::desktop::drag_out_of_window(&drag.paths);
            #[cfg(target_os = "linux")]
            let started = self.native_drag.start(&drag.paths, ctx);
            #[cfg(not(any(windows, target_os = "linux")))]
            let started = false;
            self.drag = None;
            if started {
                self.dragged_out = true;
            } else {
                self.toast(
                    tf!(
                        "Arraste indisponível. Use {} e {}.",
                        "Drag unavailable. Use {} and {}.",
                        shortcut!("C"),
                        shortcut!("V")
                    ),
                    ToastKind::Warning,
                );
            }
            return;
        }
        if !down {
            let paths = self.drag.take().map(|d| d.paths).unwrap_or_default();
            if let (Some(target), Some(kind)) = (hover, kind) {
                self.nav_focus = None;
                self.transfer(paths, target, kind, false);
            }
            return;
        }

        ctx.set_cursor_icon(match kind {
            Some(Transfer::Copy) => egui::CursorIcon::Copy,
            Some(Transfer::Move) => egui::CursorIcon::Move,
            None if blocked => egui::CursorIcon::NoDrop,
            None => egui::CursorIcon::Grabbing,
        });
        let Some(pos) = pos else { return };
        let destination = kind.zip(hover.as_deref());
        paint_drag_label(ctx, pos, drag_label(&drag.paths, destination));
    }

    /// Relê a pasta depois de um arrasto entregue ao sistema.
    fn watch_drag_out(&mut self, ctx: &egui::Context) {
        // O arrasto entregue ao sistema terminou (o botão foi solto): o outro programa pode ter
        // movido os itens, então a lista é lida de novo.
        let folder_time = |app: &Self| {
            std::fs::metadata(&app.ctrl.state.active_tab().current_path)
                .and_then(|m| m.modified())
                .ok()
        };
        if self.dragged_out && !ctx.input(|i| i.pointer.primary_down()) {
            self.dragged_out = false;
            self.reload_keep_selection();
            self.drag_out_watch =
                Some((Instant::now() + Duration::from_secs(10), folder_time(self)));
        }
        // O Explorador, por exemplo, move os itens em segundo plano depois de recebê-los: a pasta
        // é lida de novo quando a data dela muda, por alguns segundos.
        if let Some((until, seen)) = self.drag_out_watch {
            let now = folder_time(self);
            if now != seen {
                self.reload_keep_selection();
            }
            self.drag_out_watch = (Instant::now() < until).then_some((until, now));
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

/// Texto da etiqueta: o que está sendo arrastado e, sobre um destino, o que vai acontecer.
fn drag_label(paths: &[PathBuf], destination: Option<(Transfer, &Path)>) -> String {
    let count = paths.len();
    let subject = if count == 1 {
        display_name(&paths[0])
    } else {
        tf!("{count} itens", "{count} items")
    };
    match destination {
        Some((kind, target)) => {
            let verb = if kind == Transfer::Copy {
                t!("Copiar", "Copy")
            } else {
                t!("Mover", "Move")
            };
            let dest = display_name(target);
            if count == 1 {
                tf!("{verb} para {dest}", "{verb} to {dest}")
            } else {
                tf!("{verb} {subject} para {dest}", "{verb} {subject} to {dest}")
            }
        }
        None => subject,
    }
}

fn paint_drag_label(ctx: &egui::Context, pos: Pos2, text: String) {
    let p = fluent::pal();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("gt-item-drag"),
    ));
    let galley = painter.layout_no_wrap(text, fluent::font(fluent::BODY), p.text);
    let pad = Vec2::new(fluent::SP_S, fluent::SP_XS);
    let mut rect = Rect::from_min_size(pos + LABEL_OFFSET, galley.size() + 2.0 * pad);
    // Mantém a etiqueta dentro da janela.
    let screen = ctx.content_rect();
    rect = rect.translate(Vec2::new(
        (screen.right() - rect.right()).min(0.0),
        (screen.bottom() - rect.bottom()).min(0.0),
    ));
    painter.rect(
        rect,
        fluent::cr(fluent::RADIUS_CONTROL),
        p.bg_flyout,
        Stroke::new(1.0, p.stroke_flyout),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, p.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drag(paths: &[&str]) -> ItemDrag {
        ItemDrag {
            paths: paths.iter().map(PathBuf::from).collect(),
            hover: None,
            blocked: false,
            same_fs: None,
        }
    }

    #[test]
    fn recusa_o_proprio_item_e_descendentes() {
        let d = drag(&["/a/pasta", "/a/arquivo.txt"]);
        assert!(!d.accepts(Path::new("/a/pasta")));
        assert!(!d.accepts(Path::new("/a/pasta/sub/outra")));
        assert!(d.accepts(Path::new("/a/pasta2")));
        assert!(d.accepts(Path::new("/b")));
    }

    #[test]
    fn recusa_a_pasta_onde_os_itens_ja_estao() {
        let d = drag(&["/a/x", "/a/y"]);
        assert!(!d.accepts(Path::new("/a")));
        // Itens de pastas diferentes (resultado de pesquisa): a pasta de um deles ainda serve.
        let d = drag(&["/a/x", "/b/y"]);
        assert!(d.accepts(Path::new("/a")));
    }
}
