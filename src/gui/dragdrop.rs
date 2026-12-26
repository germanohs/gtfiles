//! Arrastar e soltar, como no Windows Explorer: arrasta os itens selecionados da lista para uma
//! pasta (na lista, na árvore/locais laterais ou na barra de caminho) ou para outro programa. Move
//! quando a origem e o destino estão no mesmo sistema de arquivos e copia quando não estão; Ctrl
//! força copiar e Shift força mover. A operação em si é a mesma de colar (`GtApp::transfer`).
//!
//! O arrasto é o do sistema desde o começo, também dentro da janela. O arrasto interno do Rune não
//! serve: no Wayland ele oferece um formato só dele, e nenhum outro programa aceita os arquivos.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kit_rune::prelude::*;
use kit_rune::rune::{
    DragItem, DragOperation, DragOperations, DragOutcome, DropDescription, DropFeedback, Mods,
    PointerEvent, WakeKey,
};

use super::app::{GtApp, Transfer};
use crate::core::models::folder_display_name;
use crate::platform::fs_ops::same_filesystem;

/// Faixa junto às bordas da lista que rola a lista durante um arrasto, em pontos.
const SCROLL_EDGE: f32 = 32.0;
/// De quanto em quanto tempo a lista anda com o ponteiro parado na borda.
const SCROLL_TICK: Duration = Duration::from_millis(16);

/// Arrasto de itens que começou aqui.
pub struct ItemDrag {
    paths: Vec<PathBuf>,
    /// Pasta sob o ponteiro.
    target: Option<Target>,
}

struct Target {
    folder: Arc<Path>,
    /// Ela fica no mesmo sistema de arquivos da origem.
    same_fs: bool,
    /// O que acontece se soltar ali.
    kind: Transfer,
}

/// A pasta pode receber os itens? Não, se for um deles ou estiver dentro de um deles, nem se todos
/// já estiverem nela.
fn accepts(paths: &[PathBuf], target: &Path) -> bool {
    !paths.iter().any(|p| target.starts_with(p))
        && !paths.iter().all(|p| p.parent() == Some(target))
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl GtApp {
    /// O pedaço da linha `at` que arrasta o item. Se ele faz parte da seleção, vai a seleção
    /// inteira; se não faz, a seleção passa a ser só ele.
    pub(super) fn drag_handle(&self, handle: El, at: usize) -> El {
        let handle = handle.on_background_press(move |s: &mut GtApp, tx: &mut Tx| {
            if s.list_blocked() {
                return;
            }
            let mods = tx.mods();
            tx.focus("list", false);
            s.click_row(at, tx.press_clicks(), mods.shift, mods.cmd);
        });
        self.drag_source(
            handle,
            move |s| s.paths_dragged_from(at),
            move |s| {
                if let Some(idx) = s.ctrl.state.visible.get(at)
                    && !s.selected.contains(idx)
                {
                    s.select_row(at, false, false);
                }
            },
        )
    }

    /// Faz `el` arrastar os caminhos de `paths`. `started` roda quando o arrasto começa.
    pub(super) fn drag_source(
        &self,
        el: El,
        paths: impl Fn(&GtApp) -> Vec<PathBuf> + 'static,
        started: impl Fn(&mut GtApp) + 'static,
    ) -> El {
        let paths = std::rc::Rc::new(paths);
        let dragged = std::rc::Rc::clone(&paths);
        el.drag_out(move |s: &GtApp| {
            let paths = paths(s);
            (!paths.is_empty()).then(|| {
                let item = paths.iter().fold(DragItem::new(), DragItem::file);
                item.allow_move()
                    .within_app()
                    .opaque(s.ui.kit().c.surface_raised)
            })
        })
        .on_drag_start(move |s: &mut GtApp, _| {
            s.rename = None;
            s.band = None;
            s.drag = Some(ItemDrag {
                paths: dragged(s),
                target: None,
            });
            started(s);
        })
        .on_drag_end(|s: &mut GtApp, outcome: DragOutcome, _| {
            // Sem `drag`, os itens foram soltos aqui, e a operação já cuida da lista.
            let elsewhere = s.drag.take().is_some();
            if elsewhere && matches!(outcome, DragOutcome::Copied | DragOutcome::Moved) {
                s.watch_folder();
                s.reload_keep_selection();
            }
        })
    }

    fn paths_dragged_from(&self, at: usize) -> Vec<PathBuf> {
        let st = &self.ctrl.state;
        match st.visible.get(at) {
            Some(_) if st.is_loading => Vec::new(),
            Some(idx) if self.selected.contains(idx) => self.selected_paths(),
            Some(&idx) => vec![st.all_items[idx].full_path.clone()],
            None => Vec::new(),
        }
    }

    /// Faz de `zone` a área de uma pasta que recebe os itens arrastados, com destaque enquanto o
    /// ponteiro está sobre ela. O que vem de outro programa passa direto e entra na pasta atual.
    pub(super) fn drop_zone(&self, zone: El, k: &Kit, folder: &Path) -> El {
        let over = self
            .drop_target()
            .is_some_and(|target| *target.folder == *folder);
        let zone = if over {
            zone.fill(k.c.hover).border(1.0, k.c.bg_accent)
        } else {
            zone
        };
        let folder: Arc<Path> = folder.into();
        let (wanted, offered) = (Arc::clone(&folder), Arc::clone(&folder));
        let (left, moved) = (Arc::clone(&folder), Arc::clone(&folder));
        zone.accepts_drag(move |s: &GtApp, paths| s.drag.is_some() && accepts(paths, &wanted))
            .drop_feedback(move |s: &GtApp, info| {
                let known = s.drop_target().filter(|t| t.folder == offered);
                let kind = drop_kind(info.mods(), known.is_none_or(|t| t.same_fs));
                let name = display_name(&offered);
                let (operation, description) = match kind {
                    Transfer::Move => (DragOperation::Move, DropDescription::move_to(name)),
                    Transfer::Copy => (DragOperation::Copy, DropDescription::copy_to(name)),
                };
                // Aceitar as duas deixa o Wayland trocar uma pela outra com Ctrl e Shift.
                DropFeedback::from(operation)
                    .accepts(DragOperations::COPY | DragOperations::MOVE)
                    .description(description)
            })
            .on_drop_hover(move |s: &mut GtApp, over, _| {
                // Ao passar direto de uma pasta para outra, a saída pode chegar depois da entrada.
                if !over && s.drop_target().is_some_and(|t| t.folder == left) {
                    s.set_drop_target(None);
                }
            })
            .on_drop_move(move |s: &mut GtApp, _, tx| s.hover_drop(&moved, tx))
            .on_drop_files(move |s: &mut GtApp, files, tx| {
                let same_fs = s.drop_target().is_none_or(|t| t.same_fs);
                let kind = chosen_kind(tx, same_fs);
                s.drag = None;
                s.nav_focus = None;
                s.transfer(files.to_vec(), folder.to_path_buf(), kind, false);
            })
    }

    fn drop_target(&self) -> Option<&Target> {
        self.drag.as_ref()?.target.as_ref()
    }

    fn set_drop_target(&mut self, target: Option<Target>) {
        if let Some(drag) = &mut self.drag {
            drag.target = target;
        }
    }

    fn hover_drop(&mut self, folder: &Arc<Path>, tx: &Tx) {
        let known = self
            .drop_target()
            .filter(|t| t.folder == *folder)
            .map(|t| t.same_fs);
        let source = self.drag.as_ref().and_then(|drag| drag.paths.first());
        // Consulta o disco só ao entrar na pasta.
        let same_fs =
            known.unwrap_or_else(|| source.is_none_or(|source| same_filesystem(source, folder)));
        self.set_drop_target(Some(Target {
            folder: Arc::clone(folder),
            same_fs,
            kind: chosen_kind(tx, same_fs),
        }));
    }

    /// Durante um arrasto, o que vai acontecer se soltar agora. Aparece na barra de status.
    pub(super) fn drag_message(&self) -> Option<String> {
        let drag = self.drag.as_ref()?;
        let target = drag.target.as_ref();
        Some(drag_label(
            &drag.paths,
            target.map(|t| (t.kind, &*t.folder)),
        ))
    }

    /// Recebe na pasta atual os arquivos de outro programa, em qualquer página, dizendo onde eles vão
    /// cair. Os itens daqui só entram em pastas.
    pub(super) fn current_folder_zone(&self, page: El, k: &Kit) -> El {
        page.children(self.drop_hint.then(|| self.drop_hint_box(k)))
            .accepts_drag(|s: &GtApp, _| s.drag.is_none())
            .on_drop_hover(|s: &mut GtApp, over, _| s.drop_hint = over)
            .on_drop_files(|s: &mut GtApp, files, _| {
                let target = s.ctrl.state.active_tab().current_path.clone();
                if !files.iter().all(|p| p.parent() == Some(target.as_path())) {
                    s.import_paths(files.to_vec(), target, false);
                }
            })
    }

    fn drop_hint_box(&self, k: &Kit) -> El {
        let folder = folder_display_name(&self.ctrl.state.active_tab().current_path);
        let message = text(tf!(
            "Solte para copiar para {folder}",
            "Drop to copy to {folder}"
        ))
        .font(kit_rune::theme::HEADING)
        .truncate();
        el().key("drop-hint")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .padding(8.0)
            .child(
                col()
                    .w_full()
                    .h_full()
                    .center()
                    .padding(16.0)
                    .radius(8.0)
                    .fill(k.c.bg_accent.alpha(0.1))
                    .border(2.0, k.c.bg_accent)
                    .child(
                        row()
                            .max_w_full()
                            .padding(16.0)
                            .radius(8.0)
                            .fill(k.c.surface_raised)
                            .border(1.0, k.c.border_base)
                            .child(message),
                    ),
            )
    }

    /// Faz a lista andar enquanto um arrasto está junto à borda de cima ou de baixo.
    pub(super) fn scrolls_while_dragging(&self, list: El) -> El {
        list.on_drop_move_within(|s: &mut GtApp, at: PointerEvent, _| {
            s.scroll_at_edge(at.y, SCROLL_EDGE);
        })
        .on_drop_hover_within(|s: &mut GtApp, over, _| {
            if !over {
                s.list.drag_scroll = 0.0;
            }
        })
    }

    /// Quanto a lista anda por vez com o ponteiro na altura `y` dela: nada, fora da faixa de `edge`
    /// pontos junto às bordas.
    pub(super) fn scroll_at_edge(&mut self, y: f32, edge: f32) {
        let past = y - self.list.height + edge;
        self.list.drag_scroll = if y < edge {
            (y - edge) / 4.0
        } else {
            past.max(0.0) / 4.0
        };
    }

    pub(super) fn scroll_dragged_list(&mut self, tx: &mut Tx) {
        let rows = self.ctrl.state.visible.len() as f32 * self.row_height();
        let end = (rows - self.list.height).max(0.0);
        let to = (self.list.offset + self.list.drag_scroll).clamp(0.0, end);
        if to != self.list.offset {
            tx.scroll_to_instant("list-scroll", 0.0, to);
            tx.wake_after_key(WakeKey::new(5), SCROLL_TICK);
        }
    }

    fn folder_time(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(&self.ctrl.state.active_tab().current_path)
            .and_then(|m| m.modified())
            .ok()
    }

    fn watch_folder(&mut self) {
        self.drag_out_watch = Some((Instant::now() + Duration::from_secs(10), self.folder_time()));
    }

    /// Relê a pasta quando a data dela muda, por alguns segundos depois de um arrasto entregue a
    /// outro programa: o Explorador, por exemplo, move os itens em segundo plano.
    pub(super) fn watch_drag_out(&mut self, tx: &mut Tx) -> bool {
        let Some((until, seen)) = self.drag_out_watch else {
            return false;
        };
        let now = self.folder_time();
        self.drag_out_watch = (Instant::now() < until).then_some((until, now));
        if self.drag_out_watch.is_some() {
            tx.wake_after_key(WakeKey::new(2), Duration::from_millis(250));
        }
        if now != seen {
            self.reload_keep_selection();
        }
        now != seen
    }
}

/// Ctrl copia, Shift move; sem eles, move dentro do mesmo sistema de arquivos.
fn drop_kind(mods: Mods, same_fs: bool) -> Transfer {
    if !mods.cmd && (mods.shift || same_fs) {
        Transfer::Move
    } else {
        Transfer::Copy
    }
}

/// A ação combinada com o sistema, que no Wayland é quem vê as teclas durante o arrasto.
fn chosen_kind(tx: &Tx, same_fs: bool) -> Transfer {
    match tx.drop_operation() {
        Some(DragOperation::Move) => Transfer::Move,
        Some(DragOperation::Copy) => Transfer::Copy,
        _ => drop_kind(tx.drag_mods(), same_fs),
    }
}

/// Texto do arrasto: o que está sendo arrastado e, sobre um destino, o que vai acontecer.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn recusa_o_proprio_item_e_descendentes() {
        let d = paths(&["/a/pasta", "/a/arquivo.txt"]);
        assert!(!accepts(&d, Path::new("/a/pasta")));
        assert!(!accepts(&d, Path::new("/a/pasta/sub/outra")));
        assert!(accepts(&d, Path::new("/a/pasta2")));
        assert!(accepts(&d, Path::new("/b")));
    }

    #[test]
    fn recusa_a_pasta_onde_os_itens_ja_estao() {
        assert!(!accepts(&paths(&["/a/x", "/a/y"]), Path::new("/a")));
        // Itens de pastas diferentes (resultado de pesquisa): a pasta de um deles ainda serve.
        assert!(accepts(&paths(&["/a/x", "/b/y"]), Path::new("/a")));
    }
}
