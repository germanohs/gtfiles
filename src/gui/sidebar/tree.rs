//! Árvore de pastas: subpastas lidas em segundo plano, nós abertos e menu de contexto.
use eframe::egui::{self, Align2, Pos2, Rect, Sense, Vec2};
use std::path::Path;

use super::Action;
use crate::core::models::IconKind;
use crate::fluent::{self, icon as I};
use crate::gui::app::GtApp;
use crate::gui::controls::{menu_choice, paint_row_background};

/// Uma pasta da árvore.
struct Node<'a> {
    path: &'a Path,
    label: &'a str,
    icon: &'a str,
    depth: usize,
}

impl GtApp {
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

    pub(super) fn tree_group(
        &mut self,
        ui: &mut egui::Ui,
        current: &Path,
        action: &mut Option<Action>,
    ) {
        let open = self.section_header(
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
        if !open {
            return;
        }
        let home = crate::platform::paths::home_dir();
        let root = crate::platform::paths::fallback_root();
        let system = t!("Sistema de arquivos", "File system");
        for (path, label, icon) in [
            (&home, t!("Início", "Home"), I::HOUSE),
            (&root, system, I::HARD_DRIVES),
        ] {
            let depth = 0;
            let node = Node {
                path,
                label,
                icon,
                depth,
            };
            self.tree_node(ui, node, current, action);
        }
    }

    fn tree_node(
        &mut self,
        ui: &mut egui::Ui,
        node: Node<'_>,
        current: &Path,
        action: &mut Option<Action>,
    ) {
        let Node { path, depth, .. } = node;
        if depth > 40 {
            return;
        }
        let expanded = self.tree_expanded.contains(path);
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
        let indent = 6.0 + depth as f32 * 14.0;
        let active = path == current;
        if ui.is_rect_visible(rect) {
            paint_row_background(ui, rect, active, resp.hovered(), 16.0);
            let has_kids = self.tree_children.get(path).is_none_or(|c| !c.is_empty());
            paint_node(ui, rect, indent, &node, has_kids.then_some(expanded));
        }
        // Clique na seta expande/recolhe; no nome, abre a pasta.
        let caret = Rect::from_min_size(
            Pos2::new(rect.left() + indent - 2.0, rect.top()),
            Vec2::new(18.0, rect.height()),
        );
        let on_caret = resp
            .interact_pointer_pos()
            .is_some_and(|pos| caret.contains(pos));
        if resp.clicked() && !on_caret {
            *action = Some(Action::Open(path.to_path_buf()));
        }
        if resp.double_clicked() || (resp.clicked() && on_caret) {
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
                        let node = Node {
                            path: child,
                            label: name,
                            icon: I::FOLDER,
                            depth: depth + 1,
                        };
                        self.tree_node(ui, node, current, action);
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

    fn path_context_menu(&mut self, r: &egui::Response, path: &Path) {
        fluent::context_menu(r, |ui| {
            if menu_choice(ui, Some(I::SCISSORS), shortcut!("Recortar", "Cut", "X"), "") {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], true);
            }
            if menu_choice(ui, Some(I::COPY), shortcut!("Copiar", "Copy", "C"), "") {
                self.put_paths_on_clipboard(vec![path.to_path_buf()], false);
            }
            if menu_choice(
                ui,
                Some(I::CLIPBOARD),
                shortcut!("Colar dentro", "Paste inside", "V"),
                "",
            ) {
                self.paste_into(ui.ctx(), Some(path.to_path_buf()), false);
            }
            fluent::divider(ui);
            if menu_choice(
                ui,
                Some(I::PLUS),
                t!("Abrir em nova aba", "Open in new tab"),
                "",
            ) {
                self.open_tab(path.to_path_buf());
            }
            self.terminal_menu_items(ui, path, "");
            if menu_choice(ui, Some(I::INFO), t!("Propriedades", "Properties"), "") {
                self.open_properties(vec![path.to_path_buf()]);
            }
            fluent::divider(ui);
            let is_fav = self.ctrl.state.favorites.iter().any(|f| f.path == path);
            if menu_choice(
                ui,
                Some(I::STAR),
                if is_fav {
                    t!("Remover dos favoritos", "Remove from favorites")
                } else {
                    t!("Favoritar", "Add to favorites")
                },
                "",
            ) {
                self.ctrl.toggle_favorite_path(path);
            }
        });
    }
}

/// Seta (`expanded`: `None` quando não há subpastas), ícone e nome.
fn paint_node(ui: &egui::Ui, rect: Rect, indent: f32, node: &Node<'_>, expanded: Option<bool>) {
    let p = fluent::pal();
    if let Some(expanded) = expanded {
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
        node.icon,
        fluent::icon_fill_font(15.0),
        if node.depth == 0 {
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
        node.label,
        egui::FontId::proportional(13.0),
        p.text,
    );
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
