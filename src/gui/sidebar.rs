//! Barra lateral: lugares XDG, favoritos, unidades (USB/discos/LUKS) e rede.
use crate::fluent;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Vec2};

use super::app::GtApp;
use super::modals::Modal;
use super::network_dialog::NetworkForm;
use crate::core::models::{IconKind, format_size};
use crate::fluent::icon as I;

use super::controls::{paint_row_background, volume_icon};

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

    /// Ocultos valem também para a árvore: as pastas já lidas nela são relidas com o filtro novo.
    pub fn set_show_hidden(&mut self, show: bool) {
        if self.ctrl.state.show_hidden == show {
            return;
        }
        self.ctrl.set_show_hidden(show);
        // Os nós abertos mantêm a lista até a nova chegar; pedidos com o filtro antigo são descartados.
        // shortcut: nós fechados perdem a lista e mostram a seta até serem abertos, reler também esses se incomodar.
        self.tree_pending.clear();
        self.tree_children
            .retain(|k, _| self.tree_expanded.contains(k));
        for path in self.tree_expanded.clone() {
            self.tree_refresh(&path);
        }
    }

    /// Pede (em segundo plano) as subpastas de `path` para a árvore.
    pub fn tree_request(&mut self, path: &Path) {
        if !self.tree_children.contains_key(path) && !self.tree_pending.values().any(|p| p == path)
        {
            self.tree_refresh(path);
        }
    }

    /// Relê as subpastas de `path` sem apagar as atuais, que ficam na tela até a resposta (sem piscar).
    /// Um pedido anterior ainda em andamento é descartado: pode ter lido a pasta antes da mudança.
    pub fn tree_refresh(&mut self, path: &Path) {
        self.tree_pending.retain(|_, p| p.as_path() != path);
        let id = self.ctrl.state.alloc_tree_node_id();
        self.tree_pending.insert(id, path.to_path_buf());
        self.ctrl.load_tree_children(id, path.to_path_buf());
    }

    /// Expande na árvore todos os ancestrais de `path` (a partir de Início ou da raiz do sistema).
    pub fn reveal_in_tree(&mut self, path: &Path) {
        let home = crate::platform::paths::home_dir();
        let base = if path.starts_with(&home) {
            home
        } else {
            crate::platform::paths::fallback_root()
        };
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
            paint_row_background(ui, rect, active, resp.hovered(), 16.0);
            let has_kids = self.tree_children.get(path).is_none_or(|c| !c.is_empty());
            if has_kids {
                ui.painter().text(
                    Pos2::new(rect.left() + indent + 6.0, rect.center().y),
                    Align2::CENTER_CENTER,
                    if expanded {
                        I::CARET_DOWN
                    } else {
                        I::CARET_RIGHT
                    },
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
                if depth == 0 {
                    fluent::accent().fill
                } else {
                    folder_color
                },
            );
            let clip = Rect::from_min_max(
                Pos2::new(rect.left() + indent + 34.0, rect.top()),
                Pos2::new(rect.right() - 4.0, rect.bottom()),
            );
            ui.painter().with_clip_rect(clip).text(
                Pos2::new(clip.left(), rect.center().y),
                Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.0),
                p.text,
            );
        }
        // Clique na seta expande/recolhe; no nome, abre a pasta.
        let caret = Rect::from_min_size(
            Pos2::new(rect.left() + indent - 2.0, rect.top()),
            Vec2::new(18.0, rect.height()),
        );
        let on_caret = resp
            .interact_pointer_pos()
            .is_some_and(|pos| caret.contains(pos));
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
        Self::drop_target(&mut self.drag, ui, rect, path);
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
        let current = self.ctrl.state.active_tab().current_path.clone();
        let mut nav: Option<PathBuf> = None;
        // O menu pode remover a própria linha. Aplique a ação só depois de ler a lista.
        enum Action {
            Navigate(PathBuf),
            NewTab(PathBuf),
            RemoveFavorite(PathBuf),
            Mount(usize),
            Unmount(usize, bool),
            Properties(usize),
            Disconnect(usize),
            RemoveBookmark(usize),
        }
        let mut action = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let show_tree = self.section_header(
                    ui,
                    "arvore",
                    t!("Árvore de pastas", "Folder tree"),
                    |app, ui| {
                        if fluent::icon_button_small(
                            ui,
                            I::TREE_STRUCTURE,
                            t!(
                                "Mostrar a pasta atual na árvore",
                                "Show the current folder in the tree"
                            ),
                            22.0,
                        )
                        .clicked()
                        {
                            let cur = app.ctrl.state.active_tab().current_path.clone();
                            app.reveal_in_tree(&cur);
                        }
                    },
                );
                if show_tree {
                    let home = crate::platform::paths::home_dir();
                    self.tree_node(
                        ui,
                        &home,
                        t!("Início", "Home"),
                        I::HOUSE,
                        0,
                        &current,
                        &mut nav,
                    );
                    let root = crate::platform::paths::fallback_root();
                    self.tree_node(
                        ui,
                        &root,
                        t!("Sistema de arquivos", "File system"),
                        I::HARD_DRIVES,
                        0,
                        &current,
                        &mut nav,
                    );
                }

                let show_favs = self.section_header(
                    ui,
                    "favoritos",
                    t!("Favoritos", "Favorites"),
                    |app, ui| {
                        let fav = app.ctrl.state.is_favorite();
                        if fluent::icon_button_small(
                            ui,
                            if fav { I::X } else { I::PLUS },
                            if fav {
                                t!(
                                    "Remover a pasta atual dos favoritos",
                                    "Remove the current folder from favorites"
                                )
                            } else {
                                t!(
                                    "Favoritar a pasta atual",
                                    "Add the current folder to favorites"
                                )
                            },
                            22.0,
                        )
                        .clicked()
                        {
                            app.ctrl.toggle_favorite();
                        }
                    },
                );
                let favs = if show_favs {
                    self.ctrl.state.favorites.as_slice()
                } else {
                    &[]
                };
                if favs.is_empty() && show_favs {
                    ui.label(
                        RichText::new(t!(
                            "   Use + para fixar a pasta atual",
                            "   Use + to pin the current folder"
                        ))
                        .size(11.5)
                        .color(p.text_tertiary),
                    );
                }
                let star = fluent::kind_color(IconKind::Folder);
                for f in favs {
                    let r = Self::sidebar_row(ui, I::STAR, star, &f.name, None, current == f.path);
                    if r.clicked() {
                        nav = Some(f.path.clone());
                    }
                    Self::drop_target(&mut self.drag, ui, r.rect, &f.path);
                    fluent::context_menu(&r, |ui| {
                        if fluent::menu_item(
                            ui,
                            Some(I::PLUS),
                            t!("Abrir em nova aba", "Open in new tab"),
                            "",
                        )
                        .clicked()
                        {
                            action = Some(Action::NewTab(f.path.clone()));
                            ui.close();
                        }
                        if fluent::menu_item(
                            ui,
                            Some(I::X),
                            t!("Remover dos favoritos", "Remove from favorites"),
                            "",
                        )
                        .clicked()
                        {
                            action = Some(Action::RemoveFavorite(f.path.clone()));
                            ui.close();
                        }
                    });
                }

                let show_vols = self.section_header(
                    ui,
                    "unidades",
                    t!("Este computador", "This computer"),
                    |app, ui| {
                        if fluent::icon_button_small(
                            ui,
                            I::ARROWS_CLOCKWISE,
                            t!(
                                "Atualizar discos e partições",
                                "Refresh disks and partitions"
                            ),
                            22.0,
                        )
                        .clicked()
                        {
                            app.ctrl.refresh_sidebar_data();
                        }
                    },
                );
                let vols = if show_vols {
                    self.ctrl.state.storage_volumes.as_slice()
                } else {
                    &[]
                };
                let root = crate::platform::paths::fallback_root();
                for (i, v) in vols.iter().enumerate() {
                    let icon = volume_icon(v);
                    let color = if v.is_mounted() {
                        p.success
                    } else {
                        p.text_tertiary
                    };
                    let active = v
                        .mount_point
                        .as_ref()
                        .is_some_and(|m| current.starts_with(m) && *m != root)
                        || (v.is_system_root && current == root);
                    let size = if v.size_bytes > 0 {
                        Some(format_size(v.size_bytes))
                    } else {
                        None
                    };
                    // O nome do volume já traz o tamanho ("vmWin · 341,80 GB"): não repete à direita.
                    let size = size.filter(|sz| !v.display_name.contains(sz.as_str()));
                    let r = Self::sidebar_row(
                        ui,
                        icon,
                        color,
                        &v.display_name,
                        size.as_deref(),
                        active,
                    );
                    let r = r.on_hover_text(&v.tooltip);
                    if let Some(mp) = &v.mount_point {
                        Self::drop_target(&mut self.drag, ui, r.rect, mp);
                    }
                    if r.clicked() {
                        if let Some(mp) = &v.mount_point {
                            nav = Some(mp.clone());
                        } else {
                            action = Some(Action::Mount(i));
                        }
                    }
                    fluent::context_menu(&r, |ui| {
                        if let Some(mp) = &v.mount_point {
                            if fluent::menu_item(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "")
                                .clicked()
                            {
                                action = Some(Action::Navigate(mp.clone()));
                                ui.close();
                            }
                            if fluent::menu_item(
                                ui,
                                Some(I::PLUS),
                                t!("Abrir em nova aba", "Open in new tab"),
                                "",
                            )
                            .clicked()
                            {
                                action = Some(Action::NewTab(mp.clone()));
                                ui.close();
                            }
                        } else if v.device_path.is_some() {
                            let label = if v.is_encrypted {
                                t!("Desbloquear e montar…", "Unlock and mount…")
                            } else {
                                t!("Montar", "Mount")
                            };
                            if fluent::menu_item(ui, Some(I::LOCK_OPEN), label, "").clicked() {
                                action = Some(Action::Mount(i));
                                ui.close();
                            }
                        }
                        if (v.is_mounted() || v.device_path.is_some())
                            && fluent::menu_item(
                                ui,
                                Some(I::INFO),
                                t!("Propriedades", "Properties"),
                                "",
                            )
                            .clicked()
                        {
                            action = Some(Action::Properties(i));
                            ui.close();
                        }
                        if v.is_mounted() && !v.is_system_root && v.device_path.is_some() {
                            fluent::divider(ui);
                            if fluent::menu_item(ui, Some(I::EJECT), t!("Desmontar", "Unmount"), "")
                                .clicked()
                            {
                                action = Some(Action::Unmount(i, false));
                                ui.close();
                            }
                            if v.is_removable
                                && fluent::menu_item(
                                    ui,
                                    Some(I::EJECT),
                                    t!("Ejetar com segurança", "Safely eject"),
                                    "",
                                )
                                .clicked()
                            {
                                action = Some(Action::Unmount(i, true));
                                ui.close();
                            }
                        }
                    });
                }

                let show_net = self.section_header(ui, "rede", t!("Rede", "Network"), |app, ui| {
                    if fluent::icon_button_small(
                        ui,
                        I::PLUS,
                        t!("Conectar a servidor…", "Connect to server…"),
                        22.0,
                    )
                    .clicked()
                    {
                        app.network = Some(NetworkForm::default());
                    }
                });
                let shares = if show_net {
                    self.ctrl.state.mounted_network_shares.as_slice()
                } else {
                    &[]
                };
                for (i, s) in shares.iter().enumerate() {
                    let active = current.starts_with(&s.mount_point);
                    let r = Self::sidebar_row(
                        ui,
                        I::SHARE_NETWORK,
                        p.success,
                        &s.display_name,
                        Some(&s.protocol_label),
                        active,
                    );
                    let r = r.on_hover_ui(|ui| {
                        ui.label(format!("{}\n{}", s.source, s.mount_point.display()));
                    });
                    if r.clicked() {
                        nav = Some(s.mount_point.clone());
                    }
                    Self::drop_target(&mut self.drag, ui, r.rect, &s.mount_point);
                    fluent::context_menu(&r, |ui| {
                        if fluent::menu_item(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "")
                            .clicked()
                        {
                            action = Some(Action::Navigate(s.mount_point.clone()));
                            ui.close();
                        }
                        if fluent::menu_item(
                            ui,
                            Some(I::PLUGS),
                            t!("Desconectar", "Disconnect"),
                            "",
                        )
                        .clicked()
                        {
                            action = Some(Action::Disconnect(i));
                            ui.close();
                        }
                    });
                }
                let bookmarks = if show_net {
                    self.ctrl.state.settings.network_bookmarks.as_slice()
                } else {
                    &[]
                };
                for (i, bm) in bookmarks.iter().enumerate() {
                    let mounted = shares.iter().any(|s| {
                        crate::core::network_models::mounted_share_matches_bookmark(s, bm)
                    });
                    if mounted {
                        continue;
                    }
                    let r = Self::sidebar_row(
                        ui,
                        I::COMPUTER_TOWER,
                        p.text_tertiary,
                        &bm.name,
                        Some(bm.protocol.short_badge()),
                        false,
                    );
                    let r = r.on_hover_ui(|ui| {
                        ui.label(bm.display_uri());
                    });
                    if r.clicked() {
                        self.network = Some(NetworkForm::from_bookmark(bm));
                    }
                    fluent::context_menu(&r, |ui| {
                        if fluent::menu_item(
                            ui,
                            Some(I::PLUGS_CONNECTED),
                            t!("Conectar…", "Connect…"),
                            "",
                        )
                        .clicked()
                        {
                            self.network = Some(NetworkForm::from_bookmark(bm));
                            ui.close();
                        }
                        if fluent::menu_item(
                            ui,
                            Some(I::TRASH),
                            t!("Remover atalho", "Remove shortcut"),
                            "",
                        )
                        .clicked()
                        {
                            action = Some(Action::RemoveBookmark(i));
                            ui.close();
                        }
                    });
                }
                if show_net {
                    let r = Self::sidebar_row(
                        ui,
                        I::GLOBE,
                        fluent::accent().fill,
                        t!("Conectar a servidor…", "Connect to server…"),
                        None,
                        false,
                    );
                    if r.clicked() {
                        self.network = Some(NetworkForm::default());
                    }
                }

                ui.add_space(8.0);
            });

        match action {
            Some(Action::Navigate(path)) => {
                self.navigate(path);
            }
            Some(Action::NewTab(path)) => self.open_tab(path),
            Some(Action::RemoveFavorite(path)) => self.ctrl.remove_favorite(&path),
            Some(Action::Mount(i)) => {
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
            Some(Action::Unmount(i, eject)) => {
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
            Some(Action::Properties(i)) => {
                self.open_volume_properties(self.ctrl.state.storage_volumes[i].clone())
            }
            Some(Action::Disconnect(i)) => self
                .ctrl
                .disconnect_network(self.ctrl.state.mounted_network_shares[i].clone()),
            Some(Action::RemoveBookmark(i)) => {
                let bookmark = self.ctrl.state.settings.network_bookmarks[i].clone();
                self.ctrl.delete_network_bookmark(&bookmark);
            }
            None => {}
        }

        if let Some(path) = nav {
            // Foco no painel esquerdo: Ctrl+C/X/V passam a agir nesta pasta.
            if self.navigate(path.clone()) {
                self.nav_focus = Some(path);
            }
        }
    }

    fn path_context_menu(&mut self, r: &egui::Response, path: &Path) {
        fluent::context_menu(r, |ui| {
            if fluent::menu_item(ui, Some(I::SCISSORS), shortcut!("Recortar", "Cut", "X"), "")
                .clicked()
            {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], true);
                ui.close();
            }
            if fluent::menu_item(ui, Some(I::COPY), shortcut!("Copiar", "Copy", "C"), "").clicked()
            {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], false);
                ui.close();
            }
            if fluent::menu_item(
                ui,
                Some(I::CLIPBOARD),
                shortcut!("Colar dentro", "Paste inside", "V"),
                "",
            )
            .clicked()
            {
                self.paste_into(ui.ctx(), Some(path.to_path_buf()), false);
                ui.close();
            }
            fluent::divider(ui);
            if fluent::menu_item(
                ui,
                Some(I::PLUS),
                t!("Abrir em nova aba", "Open in new tab"),
                "",
            )
            .clicked()
            {
                self.open_tab(path.to_path_buf());
                ui.close();
            }
            self.terminal_menu_items(ui, path, "");
            if fluent::menu_item(ui, Some(I::INFO), t!("Propriedades", "Properties"), "").clicked()
            {
                self.open_properties(vec![path.to_path_buf()]);
                ui.close();
            }
            fluent::divider(ui);
            let is_fav = self.ctrl.state.favorites.iter().any(|f| f.path == path);
            if fluent::menu_item(
                ui,
                Some(I::STAR),
                if is_fav {
                    t!("Remover dos favoritos", "Remove from favorites")
                } else {
                    t!("Favoritar", "Add to favorites")
                },
                "",
            )
            .clicked()
            {
                self.ctrl.toggle_favorite_path(path);
                ui.close();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocultos_mantem_a_lista_dos_nos_abertos_ate_a_nova_chegar() {
        let ctx = egui::Context::default();
        let state = crate::app::state::AppState::with_settings(Default::default());
        let mut app = GtApp::from_state(&eframe::CreationContext::_new_kittest(ctx), state);
        let dir = tempfile::tempdir().unwrap();
        let (open, closed) = (dir.path().join("aberta"), dir.path().join("fechada"));
        let old = std::sync::Arc::new(vec![("velha".to_string(), open.join("velha"))]);
        app.tree_expanded.insert(open.clone());
        app.tree_children.insert(open.clone(), old.clone());
        app.tree_children.insert(closed.clone(), Default::default());
        // Já lido: tree_request não pede de novo.
        app.tree_request(&open);
        assert!(app.tree_pending.is_empty());
        let show = !app.ctrl.state.show_hidden;
        app.set_show_hidden(show);
        app.tree_refresh(&open);
        // O nó aberto mostra a lista antiga até a resposta e só o último pedido vale; o fechado é esquecido.
        assert!(std::sync::Arc::ptr_eq(&app.tree_children[&open], &old));
        assert!(!app.tree_children.contains_key(&closed));
        assert_eq!(app.tree_pending.len(), 1);
    }
}
