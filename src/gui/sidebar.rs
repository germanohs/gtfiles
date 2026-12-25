//! Barra lateral: lugares XDG, favoritos, unidades (USB/discos/LUKS) e rede.
mod places;
mod tree;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};
use std::path::PathBuf;

use super::app::GtApp;
use super::controls::paint_row_background;
use super::modals::Modal;
use crate::fluent::{self, icon as I};

/// Pedido feito nas linhas. O menu pode remover a própria linha, por isso ele só é aplicado
/// depois de a lista ser desenhada.
enum Action {
    /// Clique em uma pasta: abre e dá foco a ela no painel (Ctrl+C/X/V passam a agir nela).
    Open(PathBuf),
    Navigate(PathBuf),
    NewTab(PathBuf),
    RemoveFavorite(PathBuf),
    Mount(usize),
    Unmount(usize, bool),
    Properties(usize),
    Disconnect(usize),
    RemoveBookmark(usize),
}

impl GtApp {
    /// Estado inicial dos grupos do painel esquerdo, conforme Preferências → "Ao abrir o app".
    pub fn apply_sidebar_start_state(&mut self) {
        let closed = self.ctrl.state.settings.start_closed.clone();
        let is_closed = |k: &str| closed.iter().any(|c| c == k);
        self.ctrl.state.settings.collapsed_sections = ["arvore", "favoritos", "unidades", "rede"]
            .iter()
            .filter(|k| is_closed(k))
            .map(|k| k.to_string())
            .collect();
        self.tree_expanded.clear();
        let home = crate::platform::paths::home_dir();
        if !is_closed("sistema") {
            let root = crate::platform::paths::fallback_root();
            self.tree_expanded.insert(root.clone());
            self.tree_request(&root);
        }
        if !is_closed("inicio") {
            // Início aberto: já mostra o caminho até a pasta atual.
            let cur = self.ctrl.state.active_tab().current_path.clone();
            if cur.starts_with(&home) {
                self.reveal_in_tree(&cur);
            } else {
                self.tree_expanded.insert(home.clone());
                self.tree_request(&home);
            }
        }
    }

    fn sidebar_row(
        ui: &mut egui::Ui,
        icon: &str,
        icon_color: Color32,
        label: &str,
        trailing: Option<&str>,
        active: bool,
    ) -> egui::Response {
        let p = fluent::pal();
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
        if ui.is_rect_visible(rect) {
            // NavigationView Fluent: item selecionado = preenchimento sutil + pílula de acento 3×16.
            paint_row_background(ui, rect, active, resp.hovered(), 16.0);
            ui.painter().text(
                Pos2::new(rect.left() + 18.0, rect.center().y),
                Align2::CENTER_CENTER,
                icon,
                fluent::icon_fill_font(16.0),
                icon_color,
            );
            let right_reserved = if trailing.is_some() { 64.0 } else { 6.0 };
            let clip = Rect::from_min_max(
                Pos2::new(rect.left() + 34.0, rect.top()),
                Pos2::new(rect.right() - right_reserved, rect.bottom()),
            );
            ui.painter().with_clip_rect(clip).text(
                Pos2::new(clip.left(), rect.center().y),
                Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.0),
                if active { p.text } else { p.text_secondary },
            );
            if let Some(t) = trailing {
                ui.painter().text(
                    Pos2::new(rect.right() - 8.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    t,
                    egui::FontId::proportional(10.5),
                    p.text_tertiary,
                );
            }
        }
        resp
    }

    /// Cabeçalho de seção recolhível (clique no título); `extra` desenha botões à direita.
    fn section_header(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        extra: impl FnOnce(&mut Self, &mut egui::Ui),
    ) -> bool {
        let p = fluent::pal();
        let collapsed = self
            .ctrl
            .state
            .settings
            .collapsed_sections
            .iter()
            .any(|k| k == key);
        let mut toggle = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // Cabeçalho de grupo (BodyStrong) com chevron. Uma única área clicável cobre a linha
            // inteira (seta, nome e o espaço vazio); os botões de `extra`, adicionados depois,
            // ficam por cima dela e continuam recebendo os próprios cliques.
            let hover_bg = ui.painter().add(egui::Shape::Noop);
            let caret = ui.label(
                fluent::icon_text(
                    if collapsed {
                        I::CARET_RIGHT
                    } else {
                        I::CARET_DOWN
                    },
                    12.0,
                )
                .color(p.text_secondary),
            );
            let name = ui.label(fluent::body_strong(label));
            let text = caret.rect.union(name.rect);
            let row = Rect::from_min_max(
                Pos2::new(ui.max_rect().left(), text.top() - fluent::SP_XS),
                Pos2::new(ui.max_rect().right(), text.bottom() + fluent::SP_XS),
            );
            let r = ui.interact(row, ui.scope_id().with(("gt-section", key)), Sense::click());
            if r.hovered() {
                ui.painter().set(
                    hover_bg,
                    egui::Shape::rect_filled(row, fluent::cr(fluent::RADIUS_CONTROL), p.subtle),
                );
            }
            if r.clicked() {
                toggle = true;
            }
            r.on_hover_text(if collapsed {
                t!("Mostrar seção", "Show section")
            } else {
                t!("Recolher seção", "Collapse section")
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                extra(self, ui)
            });
        });
        ui.add_space(2.0);
        if toggle {
            let list = &mut self.ctrl.state.settings.collapsed_sections;
            if collapsed {
                list.retain(|k| k != key);
            } else {
                list.push(key.to_string());
            }
            self.ctrl.state.save_settings();
        }
        !(collapsed ^ toggle)
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        let current = self.ctrl.state.active_tab().current_path.clone();
        let mut action = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                self.tree_group(ui, &current, &mut action);
                self.favorites_group(ui, &current, &mut action);
                self.volumes_group(ui, &current, &mut action);
                self.network_group(ui, &current, &mut action);
                ui.add_space(8.0);
            });
        if let Some(action) = action {
            self.apply_sidebar_action(action);
        }
    }

    fn apply_sidebar_action(&mut self, action: Action) {
        match action {
            Action::Open(path) => {
                if self.navigate(path.clone()) {
                    self.nav_focus = Some(path);
                }
            }
            Action::Navigate(path) => {
                self.navigate(path);
            }
            Action::NewTab(path) => self.open_tab(path),
            Action::RemoveFavorite(path) => self.ctrl.remove_favorite(&path),
            Action::Mount(i) => {
                let v = &self.ctrl.state.storage_volumes[i];
                if let Some(device) = v.device_path.clone() {
                    let label = v.display_name.clone();
                    if v.is_encrypted {
                        self.modal = Some(Modal::LuksPassword {
                            device,
                            label,
                            pass: String::new(),
                        });
                    } else {
                        self.ctrl.mount_volume(device, label);
                    }
                }
            }
            Action::Unmount(i, eject) => {
                let v = &self.ctrl.state.storage_volumes[i];
                if let Some(device) = v.device_path.clone() {
                    self.ctrl.unmount_or_eject_volume(
                        device,
                        v.parent_disk.clone(),
                        v.display_name.clone(),
                        eject,
                    );
                }
            }
            Action::Properties(i) => {
                self.open_volume_properties(self.ctrl.state.storage_volumes[i].clone())
            }
            Action::Disconnect(i) => self
                .ctrl
                .disconnect_network(self.ctrl.state.mounted_network_shares[i].clone()),
            Action::RemoveBookmark(i) => {
                let bookmark = self.ctrl.state.settings.network_bookmarks[i].clone();
                self.ctrl.delete_network_bookmark(&bookmark);
            }
        }
    }
}
