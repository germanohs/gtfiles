//! Árvore de pastas: subpastas lidas em segundo plano e só as linhas à vista montadas.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kit_rune::prelude::*;
use kit_rune::rune::{GrowthSpec, Key, KeyEvent, Mods};
use kit_rune::rune_kit::Spinner;

use super::{Line, ROW_H, SidebarTarget, caret, line, with_menu};
use crate::core::models::IconKind;
use crate::gui::app::GtApp;
use crate::gui::controls::tool;
use crate::gui::filelist::kind_color;
use crate::gui::icons;
use crate::platform::paths::{fallback_root, home_dir};

/// Quanto cada nível entra para a direita.
const INDENT: f32 = 14.0;
/// Largura da seta, que é também a área de clique dela.
const CARET_W: f32 = 20.0;
/// Limite da recursão ao montar a árvore.
const MAX_DEPTH: usize = 40;
/// Pastas lidas guardadas na memória; passando disso, só as abertas ficam.
const MAX_READ: usize = 4_000;

/// Subpastas de uma pasta: nome e caminho.
type Children = Arc<Vec<(String, PathBuf)>>;

#[derive(Default)]
pub(super) struct Tree {
    /// Subpastas já lidas. Uma pasta aberta está aqui ou em `pending`.
    pub(super) children: HashMap<PathBuf, Children>,
    pub(super) expanded: HashSet<PathBuf>,
    /// Leituras em andamento, pelo número do pedido.
    pub(super) pending: HashMap<u64, PathBuf>,
    /// Ramos a reler ao concluir uma duplicação ou seu desfazer, pelo id da operação.
    refresh_after: HashMap<u64, Vec<PathBuf>>,
    /// Linhas à mostra, refeitas quando a tela é desenhada depois de uma mudança.
    rows: RefCell<Option<Rc<[Node]>>>,
    revision: u64,
}

/// Uma linha da árvore.
pub(super) struct Node {
    /// A pasta é o item `at` das subpastas da pasta de cima.
    siblings: Children,
    at: usize,
    depth: usize,
    /// A linha está em "Sistema de arquivos", e não em "Início". Uma pasta pode estar nos dois.
    system: bool,
    /// Aberta ou fechada; `None` quando não tem subpastas.
    open: Option<bool>,
    /// Aberta, à espera das subpastas.
    loading: bool,
}

impl Node {
    fn path(&self) -> &Path {
        &self.siblings[self.at].1
    }

    fn name(&self) -> &str {
        match (self.depth, self.system) {
            (0, false) => t!("Início", "Home"),
            (0, true) => t!("Sistema de arquivos", "File system"),
            _ => &self.siblings[self.at].0,
        }
    }

    fn key(&self) -> String {
        folder_key(self.system, self.path())
    }

    /// O Rune expõe os níveis da árvore em uma lista plana. Distingue pastas
    /// homônimas pela pasta pai, só nas linhas montadas, sem varrer a árvore.
    fn accessible_label(&self) -> Option<String> {
        let path = self.path();
        let name = self.name();
        if self.depth == 0 {
            return Some(format!("{name} ({})", path.display()));
        }
        let parent = path.parent()?;
        if self.system {
            return Some(format!("{name} ({})", parent.display()));
        }
        // No ramo Início, o mesmo caminho pode aparecer também sob a raiz do sistema.
        if self.depth == 1 {
            return None;
        }
        let home = path.ancestors().nth(self.depth)?;
        let relative = Path::new("~").join(parent.strip_prefix(home).ok()?);
        Some(format!("{name} ({})", relative.display()))
    }
}

/// Chave da linha de uma pasta. O resumo cobre também nomes que não são UTF-8.
pub(super) fn folder_key(system: bool, path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    (system, path).hash(&mut hasher);
    format!("n{:x}", hasher.finish())
}

impl Tree {
    fn changed(&mut self) {
        self.rows.take();
        self.revision += 1;
    }

    pub(super) fn rows(&self) -> Rc<[Node]> {
        let build = || {
            let mut rows = Vec::new();
            for (system, path) in [(false, home_dir()), (true, fallback_root())] {
                let base = Arc::new(vec![(String::new(), path)]);
                self.push(&base, 0, 0, system, &mut rows);
            }
            rows.into()
        };
        Rc::clone(self.rows.borrow_mut().get_or_insert_with(build))
    }

    /// A pasta e, se estiver aberta, o que há dentro dela.
    fn push(
        &self,
        siblings: &Children,
        at: usize,
        depth: usize,
        system: bool,
        rows: &mut Vec<Node>,
    ) {
        let path = &siblings[at].1;
        let children = self.children.get(path);
        let expanded = self.expanded.contains(path);
        rows.push(Node {
            siblings: Arc::clone(siblings),
            at,
            depth,
            system,
            open: children.is_none_or(|c| !c.is_empty()).then_some(expanded),
            loading: expanded && children.is_none(),
        });
        if let Some(children) = children.filter(|_| expanded && depth < MAX_DEPTH) {
            for child in 0..children.len() {
                self.push(children, child, depth + 1, system, rows);
            }
        }
    }
}

impl GtApp {
    pub(super) fn apply_tree_start_state(&mut self, home_closed: bool, system_closed: bool) {
        self.sidebar.tree.expanded.clear();
        self.sidebar.tree.changed();
        if !system_closed {
            self.expand_folder(&fallback_root());
        }
        if !home_closed {
            // Início aberto: já mostra o caminho até a pasta atual.
            let home = home_dir();
            let current = self.ctrl.state.active_tab().current_path.clone();
            if current.starts_with(&home) {
                self.reveal_in_tree(&current);
            } else {
                self.expand_folder(&home);
            }
        }
    }

    /// Subpastas de um nó da árvore, lidas em segundo plano.
    pub(in crate::gui) fn on_tree_children(&mut self, id: u64, children: Vec<(String, PathBuf)>) {
        let tree = &mut self.sidebar.tree;
        let Some(path) = tree.pending.remove(&id) else {
            return;
        };
        if tree.children.len() > MAX_READ {
            let expanded = &tree.expanded;
            tree.children.retain(|path, _| expanded.contains(path));
        }
        tree.children.insert(path, Arc::new(children));
        tree.changed();
    }

    pub(in crate::gui) fn tree_parents(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let tree = &self.sidebar.tree;
        if tree.expanded.is_empty() && tree.pending.is_empty() {
            return Vec::new();
        }
        let mut parents = HashSet::new();
        let mut previous = None;
        for parent in paths.iter().filter_map(|p| p.parent()) {
            if previous == Some(parent.as_os_str()) {
                continue;
            }
            previous = Some(parent.as_os_str());
            if tree.expanded.contains(parent) || tree.children.contains_key(parent) {
                parents.insert(parent);
            }
        }
        parents.into_iter().map(PathBuf::from).collect()
    }

    pub(in crate::gui) fn refresh_tree_after(&mut self, id: u64, folders: Vec<PathBuf>) {
        if !folders.is_empty() {
            self.sidebar.tree.refresh_after.insert(id, folders);
        }
    }

    pub(in crate::gui) fn finish_tree_operation(&mut self, id: u64) {
        let Some(parents) = self.sidebar.tree.refresh_after.remove(&id) else {
            return;
        };
        for parent in parents {
            if !self.sidebar.tree.expanded.contains(&parent) {
                // Um ramo recolhido volta a ser lido só ao abrir.
                let tree = &mut self.sidebar.tree;
                tree.pending.retain(|_, path| *path != parent);
                tree.children.remove(&parent);
                tree.changed();
                continue;
            }
            let st = &self.ctrl.state;
            if parent != st.active_tab().current_path
                || st.is_searching
                || st.active_tab().active_search_request.is_some()
            {
                self.tree_refresh(&parent);
            }
        }
    }

    /// A pasta atual foi relida: a árvore reflete as pastas novas e removidas dela.
    pub(in crate::gui) fn refresh_tree_node(&mut self) {
        let current = self.ctrl.state.active_tab().current_path.clone();
        if self.sidebar.tree.children.contains_key(&current) {
            self.tree_refresh(&current);
        }
    }

    /// Ocultos valem também para a árvore: as pastas já lidas nela são relidas com o filtro novo.
    pub(in crate::gui) fn set_show_hidden(&mut self, show: bool) {
        let changed = self.ctrl.state.show_hidden != show;
        self.ctrl.set_show_hidden(show);
        if !changed {
            return;
        }
        // Os nós abertos mantêm a lista até a nova chegar; pedidos com o filtro antigo são descartados.
        // shortcut: nós fechados perdem a lista e mostram a seta até serem abertos, reler também esses se incomodar.
        let tree = &mut self.sidebar.tree;
        tree.pending.clear();
        let expanded = &tree.expanded;
        tree.children.retain(|path, _| expanded.contains(path));
        tree.changed();
        for path in self.sidebar.tree.expanded.clone() {
            self.tree_refresh(&path);
        }
    }

    /// Pede (em segundo plano) as subpastas de `path`, se ainda não foram lidas.
    pub(super) fn tree_request(&mut self, path: &Path) {
        let tree = &self.sidebar.tree;
        if !tree.children.contains_key(path) && !tree.pending.values().any(|p| p == path) {
            self.tree_refresh(path);
        }
    }

    /// Relê as subpastas de `path` sem apagar as atuais, que ficam na tela até a resposta (sem piscar).
    /// Um pedido anterior ainda em andamento é descartado: pode ter lido a pasta antes da mudança.
    pub(super) fn tree_refresh(&mut self, path: &Path) {
        let id = self.ctrl.state.alloc_tree_node_id();
        let pending = &mut self.sidebar.tree.pending;
        pending.retain(|_, p| p != path);
        pending.insert(id, path.to_path_buf());
        self.ctrl.load_tree_children(id, path.to_path_buf());
    }

    fn expand_folder(&mut self, path: &Path) {
        self.sidebar.tree.expanded.insert(path.to_path_buf());
        self.sidebar.tree.changed();
        self.tree_request(path);
    }

    pub(super) fn toggle_folder(&mut self, path: &Path) {
        if self.sidebar.tree.expanded.remove(path) {
            self.sidebar.tree.changed();
        } else {
            self.expand_folder(path);
        }
    }

    /// Abre na árvore todas as pastas acima de `path` (a partir de Início ou da raiz do sistema).
    pub(super) fn reveal_in_tree(&mut self, path: &Path) {
        let home = home_dir();
        let base = if path.starts_with(&home) {
            home
        } else {
            fallback_root()
        };
        self.expand_folder(&base);
        for above in path.ancestors().skip(1) {
            if above.starts_with(&base) {
                self.expand_folder(above);
            }
        }
    }

    pub(super) fn tree_group(&self, k: &Kit, width: f32) -> El {
        let label = t!("Árvore de pastas", "Folder tree");
        let reveal = tool(
            &icons::TREE_STRUCTURE,
            t!(
                "Mostrar a pasta atual na árvore",
                "Show the current folder in the tree"
            ),
        )
        .on_press(|s: &mut GtApp| {
            let current = s.ctrl.state.active_tab().current_path.clone();
            s.reveal_in_tree(&current);
        });
        self.section(k, "arvore", label, reveal, || {
            let rows = self.sidebar.tree.rows();
            let keys = Rc::clone(&rows);
            // Mesmo com muitos níveis, a seta fica antes do centro da linha.
            // Assim há espaço para o nome e clicar no meio continua navegando.
            let max_inset = (width * 0.5 - CARET_W - 8.0).max(6.0);
            col()
                .key("tree")
                .w_full()
                .role("tree")
                .label(label)
                .focus_group()
                .growth(GrowthSpec::default())
                .virtual_rows_key_with(
                    rows.len(),
                    ROW_H,
                    move |_: &GtApp, at, emit| emit(&keys[at].key()),
                    move |s: &GtApp, at| s.tree_row(&rows[at], max_inset),
                )
                .virtual_rows_version(self.sidebar.tree.revision)
        })
    }

    fn tree_row(&self, node: &Node, max_inset: f32) -> El {
        let k = self.ui.kit();
        let path = node.path();
        let (glyph, color) = match (node.depth, node.system) {
            (0, false) => (&icon::HOUSE, k.c.text_accent),
            (0, true) => (&icon::HARD_DRIVES, k.c.text_accent),
            _ => (&icons::FOLDER_FILL, kind_color(k, IconKind::Folder)),
        };
        let active = path == self.ctrl.state.active_tab().current_path;
        let shown = Line {
            lead: Some(self.tree_caret(k, node)),
            glyph,
            color,
            name: node.name(),
            note: None,
            tip: None,
            active,
        };
        let mut row = line(k, shown)
            .pl((6.0 + node.depth as f32 * INDENT).min(max_inset))
            .role("treeitem")
            .level(node.depth as u32 + 1)
            .a11y_selected(active);
        if let Some(label) = node.accessible_label() {
            row = row.label(label);
        }
        let folder: Arc<Path> = path.into();
        if let Some(open) = node.open {
            let (by_key, by_reader) = (Arc::clone(&folder), Arc::clone(&folder));
            row = row
                .expanded(open)
                .on_key(move |s: &mut GtApp, ev: &KeyEvent, _: &mut Tx| {
                    let wanted = if open { Key::Left } else { Key::Right };
                    let hit = ev.key == wanted && ev.mods == Mods::NONE;
                    if hit {
                        s.toggle_folder(&by_key);
                    }
                    hit
                })
                .a11y_action(
                    "toggle",
                    toggle_label(open),
                    move |s: &mut GtApp, _: &mut Tx| s.toggle_folder(&by_reader),
                );
        }
        let row = row.on_press(move |s: &mut GtApp, tx: &mut Tx| {
            // O primeiro clique já abriu a pasta; o segundo a abre ou fecha na árvore.
            if tx.press_clicks() == 2 {
                s.toggle_folder(&folder);
            } else {
                s.open_place(&folder);
            }
        });
        let row = self.drop_zone(row, k, path);
        with_menu(row, SidebarTarget::Folder(path.to_path_buf()))
    }

    /// A seta. Sem subpastas fica só o espaço dela, e os nomes do mesmo nível se alinham.
    fn tree_caret(&self, k: &Kit, node: &Node) -> El {
        let place = row().size(CARET_W, ROW_H).center();
        let Some(open) = node.open else {
            return place;
        };
        let folder = node.path().to_path_buf();
        place
            .key("caret")
            .focusable(false)
            .preserve_focus_on_press(true)
            .a11y_hidden()
            .on_press(move |s: &mut GtApp| s.toggle_folder(&folder))
            .child(if node.loading {
                Spinner::new().size(12.0).build(k)
            } else {
                caret(k, open)
            })
    }
}

fn toggle_label(open: bool) -> &'static str {
    if open {
        t!("Recolher pasta", "Collapse folder")
    } else {
        t!("Expandir pasta", "Expand folder")
    }
}
