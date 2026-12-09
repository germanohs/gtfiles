//! Barra lateral: lugares XDG, favoritos, unidades (USB/discos/LUKS) e rede.
use crate::fluent;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Vec2};

use super::app::GtApp;
use super::icons as I;
use super::modals::Modal;
use super::windows::NetworkForm;
use crate::core::models::{format_size, IconKind};

impl GtApp {
    fn sidebar_row(
        &mut self,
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
            let bg = if active {
                p.subtle
            } else if resp.hovered() {
                p.subtle
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, fluent::cr(fluent::RADIUS_CONTROL), bg);
            if active {
                let bar = Rect::from_center_size(Pos2::new(rect.left() + 1.5, rect.center().y), Vec2::new(3.0, 16.0));
                ui.painter().rect_filled(bar, fluent::cr(2), fluent::accent().fill);
            }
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
        let collapsed = self.ctrl.state.settings.collapsed_sections.iter().any(|k| k == key);
        let mut toggle = false;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // Cabeçalho de grupo (BodyStrong) com chevron. Uma única área clicável cobre a linha
            // inteira (seta, nome e o espaço vazio); os botões de `extra`, adicionados depois,
            // ficam por cima dela e continuam recebendo os próprios cliques.
            let hover_bg = ui.painter().add(egui::Shape::Noop);
            let caret = ui.label(fluent::icon_text(if collapsed { I::CARET_RIGHT } else { I::CARET_DOWN }, 12.0).color(p.text_secondary));
            let name = ui.label(fluent::body_strong(label));
            let text = caret.rect.union(name.rect);
            let row = Rect::from_min_max(
                Pos2::new(ui.max_rect().left(), text.top() - fluent::SP_XS),
                Pos2::new(ui.max_rect().right(), text.bottom() + fluent::SP_XS),
            );
            let r = ui.interact(row, ui.scope_id().with(("gt-section", key)), Sense::click());
            if r.hovered() {
                ui.painter().set(hover_bg, egui::Shape::rect_filled(row, fluent::cr(fluent::RADIUS_CONTROL), p.subtle));
            }
            if r.clicked() {
                toggle = true;
            }
            r.on_hover_text(if collapsed { t!("Mostrar seção", "Show section") } else { t!("Recolher seção", "Collapse section") });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| extra(self, ui));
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

    /// Pede (em segundo plano) as subpastas de `path` para a árvore.
    pub fn tree_request(&mut self, path: &Path) {
        if self.tree_children.contains_key(path) || self.tree_pending.values().any(|p| p == path) {
            return;
        }
        let id = self.ctrl.state.alloc_tree_node_id();
        self.tree_pending.insert(id, path.to_path_buf());
        self.ctrl.load_tree_children(id, path.to_path_buf());
    }

    /// Expande na árvore todos os ancestrais de `path` (a partir de Início ou da raiz do sistema).
    pub fn reveal_in_tree(&mut self, path: &Path) {
        let home = crate::platform::paths::home_dir();
        let base = if path.starts_with(&home) { home } else { crate::platform::paths::fallback_root() };
        let mut cur = base.clone();
        self.tree_expanded.insert(cur.clone());
        self.tree_request(&cur);
        if let Ok(rest) = path.strip_prefix(&base) {
            let comps: Vec<_> = rest.components().collect();
            for (i, c) in comps.iter().enumerate() {
                cur = cur.join(c.as_os_str());
                if i + 1 < comps.len() {
                    self.tree_expanded.insert(cur.clone());
                    self.tree_request(&cur);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree_node(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        label: &str,
        icon: &str,
        depth: usize,
        current: &Path,
        nav: &mut Option<PathBuf>,
    ) {
        if depth > 40 {
            return;
        }
        let p = fluent::pal();
        let expanded = self.tree_expanded.contains(path);
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
        let indent = 6.0 + depth as f32 * 14.0;
        let active = path == current;
        if ui.is_rect_visible(rect) {
            let bg = if active {
                p.subtle
            } else if resp.hovered() {
                p.subtle
            } else {
                Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, fluent::cr(fluent::RADIUS_CONTROL), bg);
            if active {
                let bar = Rect::from_center_size(Pos2::new(rect.left() + 1.5, rect.center().y), Vec2::new(3.0, 16.0));
                ui.painter().rect_filled(bar, fluent::cr(2), fluent::accent().fill);
            }
            let has_kids = self.tree_children.get(path).is_none_or(|c| !c.is_empty());
            if has_kids {
                ui.painter().text(
                    Pos2::new(rect.left() + indent + 6.0, rect.center().y),
                    Align2::CENTER_CENTER,
                    if expanded { I::CARET_DOWN } else { I::CARET_RIGHT },
                    fluent::icon_font(11.0),
                    p.text_tertiary,
                );
            }
            let folder_color = fluent::kind_color(IconKind::Folder);
            ui.painter().text(
                Pos2::new(rect.left() + indent + 22.0, rect.center().y),
                Align2::CENTER_CENTER,
                icon,
                fluent::icon_fill_font(15.0),
                if depth == 0 { fluent::accent().fill } else { folder_color },
            );
            let clip = Rect::from_min_max(Pos2::new(rect.left() + indent + 34.0, rect.top()), Pos2::new(rect.right() - 4.0, rect.bottom()));
            ui.painter().with_clip_rect(clip).text(
                Pos2::new(clip.left(), rect.center().y),
                Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.0),
                p.text,
            );
        }
        // Clique na seta expande/recolhe; no nome, abre a pasta.
        let caret = Rect::from_min_size(Pos2::new(rect.left() + indent - 2.0, rect.top()), Vec2::new(18.0, rect.height()));
        let on_caret = resp.interact_pointer_pos().is_some_and(|pos| caret.contains(pos));
        if resp.clicked() {
            if on_caret {
                if expanded {
                    self.tree_expanded.remove(path);
                } else {
                    self.tree_expanded.insert(path.to_path_buf());
                    self.tree_request(path);
                }
            } else {
                *nav = Some(path.to_path_buf());
            }
        }
        if resp.double_clicked() {
            if expanded {
                self.tree_expanded.remove(path);
            } else {
                self.tree_expanded.insert(path.to_path_buf());
                self.tree_request(path);
            }
        }
        self.path_context_menu(&resp, path);
        self.drop_target(ui, rect, path);
        if expanded {
            match self.tree_children.get(path).cloned() {
                Some(children) => {
                    for (name, child) in children.iter() {
                        self.tree_node(ui, child, name, I::FOLDER, depth + 1, current, nav);
                    }
                }
                None => {
                    self.tree_request(path);
                    ui.horizontal(|ui| {
                        ui.add_space(indent + 30.0);
                        ui.add(egui::Spinner::new().size(12.0));
                    });
                }
            }
        }
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = fluent::pal();
        let current = self.ctrl.state.current_path.clone();
        let mut nav: Option<PathBuf> = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let show_tree = self.section_header(ui, "arvore", t!("Árvore de pastas", "Folder tree"), |app, ui| {
                if super::app::icon_button_small(ui, I::TREE_STRUCTURE, t!("Mostrar a pasta atual na árvore", "Show the current folder in the tree")).clicked() {
                    let cur = app.ctrl.state.current_path.clone();
                    app.reveal_in_tree(&cur);
                }
            });
            if show_tree {
                let home = crate::platform::paths::home_dir();
                self.tree_node(ui, &home, t!("Início", "Home"), I::HOUSE, 0, &current, &mut nav);
                let root = crate::platform::paths::fallback_root();
                self.tree_node(ui, &root, t!("Sistema de arquivos", "File system"), I::HARD_DRIVES, 0, &current, &mut nav);
            }

            let show_favs = self.section_header(ui, "favoritos", t!("Favoritos", "Favorites"), |app, ui| {
                let fav = app.ctrl.state.is_favorite();
                if super::app::icon_button_small(ui, if fav { I::X } else { I::PLUS }, if fav { t!("Remover a pasta atual dos favoritos", "Remove the current folder from favorites") } else { t!("Favoritar a pasta atual", "Add the current folder to favorites") }).clicked() {
                    app.ctrl.toggle_favorite();
                }
            });
            let favs = if show_favs { self.ctrl.state.favorites.clone() } else { Vec::new() };
            if favs.is_empty() && show_favs {
                ui.label(RichText::new(t!("   Use + para fixar a pasta atual", "   Use + to pin the current folder")).size(11.5).color(p.text_tertiary));
            }
            let star = fluent::kind_color(IconKind::Folder);
            for f in favs {
                let r = self.sidebar_row(ui, I::STAR, star, &f.name, None, current == f.path);
                if r.clicked() {
                    nav = Some(f.path.clone());
                }
                self.drop_target(ui, r.rect, &f.path);
                let path = f.path.clone();
                fluent::context_menu(&r, |ui| {
                    if fluent::menu_item(ui, Some(I::PLUS), t!("Abrir em nova aba", "Open in new tab"), "").clicked() {
                        self.open_tab(path.clone());
                        ui.close();
                    }
                    if fluent::menu_item(ui, Some(I::X), t!("Remover dos favoritos", "Remove from favorites"), "").clicked() {
                        self.ctrl.remove_favorite(&path);
                        ui.close();
                    }
                });
            }

            let show_vols = self.section_header(ui, "unidades", t!("Este computador", "This computer"), |app, ui| {
                if super::app::icon_button_small(ui, I::ARROWS_CLOCKWISE, t!("Atualizar discos e partições", "Refresh disks and partitions")).clicked() {
                    app.ctrl.refresh_sidebar_data();
                }
            });
            let vols = if show_vols { self.ctrl.state.storage_volumes.clone() } else { Vec::new() };
            let root = crate::platform::paths::fallback_root();
            for v in vols {
                let icon = if v.is_encrypted {
                    I::LOCK
                } else if v.is_removable {
                    I::USB
                } else {
                    I::HARD_DRIVE
                };
                let color = if v.is_mounted() { p.success } else { p.text_tertiary };
                let active = v.mount_point.as_ref().is_some_and(|m| current.starts_with(m) && *m != root) || (v.is_system_root && current == root);
                let size = if v.size_bytes > 0 { Some(format_size(v.size_bytes)) } else { None };
                // O nome do volume já traz o tamanho ("vmWin · 341,80 GB"): não repete à direita.
                let size = size.filter(|sz| !v.display_name.contains(sz.as_str()));
                let r = self.sidebar_row(ui, icon, color, &v.display_name, size.as_deref(), active);
                let r = r.on_hover_text(&v.tooltip);
                if let Some(mp) = &v.mount_point {
                    self.drop_target(ui, r.rect, mp);
                }
                if r.clicked() {
                    if let Some(mp) = &v.mount_point {
                        nav = Some(mp.clone());
                    } else if let Some(dev) = &v.device_path {
                        if v.is_encrypted {
                            self.modal = Some(Modal::LuksPassword { device: dev.clone(), label: v.display_name.clone(), pass: String::new() });
                        } else {
                            self.ctrl.mount_volume(dev.clone(), v.display_name.clone());
                        }
                    }
                }
                fluent::context_menu(&r, |ui| {
                    if let Some(mp) = &v.mount_point {
                        if fluent::menu_item(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "").clicked() {
                            self.navigate(mp.clone());
                            ui.close();
                        }
                        if fluent::menu_item(ui, Some(I::PLUS), t!("Abrir em nova aba", "Open in new tab"), "").clicked() {
                            self.open_tab(mp.clone());
                            ui.close();
                        }
                        if fluent::menu_item(ui, Some(I::INFO), t!("Propriedades", "Properties"), "").clicked() {
                            self.open_volume_properties(v.clone());
                            ui.close();
                        }
                        if !v.is_system_root
                            && let Some(dev) = &v.device_path
                        {
                            fluent::divider(ui);
                            if fluent::menu_item(ui, Some(I::EJECT), t!("Desmontar", "Unmount"), "").clicked() {
                                self.ctrl.unmount_or_eject_volume(dev.clone(), v.parent_disk.clone(), v.display_name.clone(), false);
                                ui.close();
                            }
                            if v.is_removable && fluent::menu_item(ui, Some(I::EJECT), t!("Ejetar com segurança", "Safely eject"), "").clicked() {
                                self.ctrl.unmount_or_eject_volume(dev.clone(), v.parent_disk.clone(), v.display_name.clone(), true);
                                ui.close();
                            }
                        }
                    } else if let Some(dev) = &v.device_path {
                        if fluent::menu_item(ui, Some(I::LOCK_OPEN), if v.is_encrypted { t!("Desbloquear e montar…", "Unlock and mount…") } else { t!("Montar", "Mount") }, "").clicked() {
                            if v.is_encrypted {
                                self.modal = Some(Modal::LuksPassword { device: dev.clone(), label: v.display_name.clone(), pass: String::new() });
                            } else {
                                self.ctrl.mount_volume(dev.clone(), v.display_name.clone());
                            }
                            ui.close();
                        }
                        if fluent::menu_item(ui, Some(I::INFO), t!("Propriedades", "Properties"), "").clicked() {
                            self.open_volume_properties(v.clone());
                            ui.close();
                        }
                    }
                });
            }

            let show_net = self.section_header(ui, "rede", t!("Rede", "Network"), |app, ui| {
                if super::app::icon_button_small(ui, I::PLUS, t!("Conectar a servidor…", "Connect to server…")).clicked() {
                    app.network = Some(NetworkForm::default());
                }
            });
            let shares = if show_net { self.ctrl.state.mounted_network_shares.clone() } else { Vec::new() };
            for s in shares {
                let active = current.starts_with(&s.mount_point);
                let r = self.sidebar_row(ui, I::SHARE_NETWORK, p.success, &s.display_name, Some(&s.protocol_label), active);
                let r = r.on_hover_text(format!("{}\n{}", s.source, s.mount_point.display()));
                if r.clicked() {
                    nav = Some(s.mount_point.clone());
                }
                self.drop_target(ui, r.rect, &s.mount_point);
                fluent::context_menu(&r, |ui| {
                    if fluent::menu_item(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "").clicked() {
                        self.navigate(s.mount_point.clone());
                        ui.close();
                    }
                    if fluent::menu_item(ui, Some(I::PLUGS), t!("Desconectar", "Disconnect"), "").clicked() {
                        self.ctrl.disconnect_network(s.clone());
                        ui.close();
                    }
                });
            }
            let bookmarks = if show_net { self.ctrl.state.settings.network_bookmarks.clone() } else { Vec::new() };
            for bm in bookmarks {
                let mounted = self.ctrl.state.mounted_network_shares.iter().any(|s| crate::core::network_models::mounted_share_matches_bookmark(s, &bm));
                if mounted {
                    continue;
                }
                let r = self.sidebar_row(ui, I::COMPUTER_TOWER, p.text_tertiary, &bm.name, Some(bm.protocol.short_badge()), false);
                let r = r.on_hover_text(bm.display_uri());
                if r.clicked() {
                    self.network = Some(NetworkForm::from_bookmark(&bm));
                }
                fluent::context_menu(&r, |ui| {
                    if fluent::menu_item(ui, Some(I::PLUGS_CONNECTED), t!("Conectar…", "Connect…"), "").clicked() {
                        self.network = Some(NetworkForm::from_bookmark(&bm));
                        ui.close();
                    }
                    if fluent::menu_item(ui, Some(I::TRASH), t!("Remover atalho", "Remove shortcut"), "").clicked() {
                        self.ctrl.delete_network_bookmark(&bm);
                        ui.close();
                    }
                });
            }
            if show_net {
                let r = self.sidebar_row(ui, I::GLOBE, fluent::accent().fill, t!("Conectar a servidor…", "Connect to server…"), None, false);
                if r.clicked() {
                    self.network = Some(NetworkForm::default());
                }
            }

            ui.add_space(8.0);
        });

        if let Some(path) = nav {
            // Foco no painel esquerdo: Ctrl+C/X/V passam a agir nesta pasta.
            if self.navigate(path.clone()) {
                self.nav_focus = Some(path);
            }
        }
    }

    fn path_context_menu(&mut self, r: &egui::Response, path: &Path) {
        fluent::context_menu(&r, |ui| {
            if fluent::menu_item(ui, Some(I::SCISSORS), t!("Recortar (Ctrl+X)", "Cut (Ctrl+X)"), "").clicked() {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], true);
                ui.close();
            }
            if fluent::menu_item(ui, Some(I::COPY), t!("Copiar (Ctrl+C)", "Copy (Ctrl+C)"), "").clicked() {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], false);
                ui.close();
            }
            if fluent::menu_item(ui, Some(I::CLIPBOARD), t!("Colar dentro (Ctrl+V)", "Paste inside (Ctrl+V)"), "").clicked() {
                self.paste_into(Some(path.to_path_buf()), false);
                ui.close();
            }
            fluent::divider(ui);
            if fluent::menu_item(ui, Some(I::PLUS), t!("Abrir em nova aba", "Open in new tab"), "").clicked() {
                self.open_tab(path.to_path_buf());
                ui.close();
            }
            self.terminal_menu_items(ui, path, "");
            if fluent::menu_item(ui, Some(I::INFO), t!("Propriedades", "Properties"), "").clicked() {
                self.open_properties(vec![path.to_path_buf()]);
                ui.close();
            }
            fluent::divider(ui);
            let is_fav = self.ctrl.state.favorites.iter().any(|f| f.path == path);
            if fluent::menu_item(ui, Some(I::STAR), if is_fav { t!("Remover dos favoritos", "Remove from favorites") } else { t!("Favoritar", "Add to favorites") }, "").clicked() {
                self.ctrl.toggle_favorite_path(path);
                ui.close();
            }
        });
    }
}
