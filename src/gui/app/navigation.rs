//! Navegação entre pastas e abas, histórico e seleção da lista.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{GtApp, ToastKind};
use crate::app::controller::ExplorerController;
use crate::core::models::ExplorerItem;

impl GtApp {
    pub(in crate::gui) fn selection(&self) -> impl Iterator<Item = &ExplorerItem> {
        self.selected
            .iter()
            .filter_map(|&i| self.ctrl.state.all_items.get(i))
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selection().map(|i| i.full_path.clone()).collect()
    }

    pub(in crate::gui) fn selection_totals(&self) -> (usize, u64) {
        let st = &self.ctrl.state;
        if self.selected.is_empty() {
            return (0, 0);
        }
        if self.selected.len() == st.all_items.len() && st.visible.len() == st.all_items.len() {
            return (st.dir_count, st.visible_bytes);
        }
        if let Some(cached) = self.selection_totals_cache.get() {
            return cached;
        }
        let totals = self.selection().fold((0, 0), |(dirs, bytes), item| {
            if item.is_directory {
                (dirs + 1, bytes)
            } else {
                (dirs, bytes + item.size)
            }
        });
        self.selection_totals_cache.set(Some(totals));
        totals
    }

    pub(super) fn clear_selection_cache(&mut self) {
        self.selection_totals_cache.set(None);
    }

    pub fn clear_selection(&mut self) {
        self.clear_selection_cache();
        // Mexer na seleção da lista tira o foco do painel esquerdo: Ctrl+C/X/V voltam a agir na lista.
        self.nav_focus = None;
        self.selected.clear();
        self.anchor_row = None;
        self.cursor_row = None;
        self.rename = None;
    }

    /// Solicita a navegação. O resultado de leitura chega em segundo plano.
    pub fn navigate(&mut self, path: PathBuf) -> bool {
        let before = self.ctrl.state.load_version;
        self.ctrl.navigate(path, true);
        if self.ctrl.state.load_version == before {
            // Pasta removida ou inacessível (ex.: favorito antigo): fica onde está e avisa.
            let msg = self.ctrl.state.status.clone();
            self.toast(msg, ToastKind::Error);
            return false;
        }
        self.after_navigation();
        true
    }

    /// Sobe/volta/avança e já deixa selecionada (e visível) a pasta de onde se veio,
    /// como no Dolphin.
    pub fn nav_up(&mut self) {
        self.nav_step(ExplorerController::go_up);
    }

    pub fn nav_back(&mut self) {
        self.nav_step(ExplorerController::go_back);
    }

    pub fn nav_forward(&mut self) {
        self.nav_step(ExplorerController::go_forward);
    }

    fn nav_step(&mut self, step: fn(&mut ExplorerController)) {
        let from = self.ctrl.state.active_tab().current_path.clone();
        let before = self.ctrl.state.load_version;
        step(&mut self.ctrl);
        if self.ctrl.state.load_version == before {
            return; // sem para onde ir (raiz, histórico vazio): a seleção fica como está
        }
        self.after_navigation();
        self.reselect_after_nav(from);
    }

    pub(super) fn reselect_after_nav(&mut self, from: PathBuf) {
        let cur = &self.ctrl.state.active_tab().current_path;
        if *cur == from {
            return;
        }
        // Veio de uma subpasta (ou de algo dentro dela): seleciona o item filho direto.
        if let Ok(rest) = from.strip_prefix(cur)
            && let Some(first) = rest.components().next()
        {
            self.reselect = vec![cur.join(first.as_os_str())];
        }
    }

    pub fn after_navigation(&mut self) {
        self.clear_selection();
        self.reselect = Vec::new();
        let text = self.ctrl.state.active_tab().search_text.clone();
        self.search.replace_text(&text);
        self.address = None;
        self.scroll_to_row = Some(0);
        self.restore_offset = self.saved_offset();
    }

    fn saved_offset(&self) -> Option<f32> {
        let current = &self.ctrl.state.active_tab().current_path;
        self.offsets
            .iter()
            .find(|(path, _)| path == current)
            .map(|(_, offset)| *offset)
    }

    pub(in crate::gui) fn open_path(&mut self, path: PathBuf, is_directory: bool) {
        if is_directory {
            self.navigate(path);
        } else if let Err(err) = crate::platform::desktop::open_with_default_app(&path) {
            self.toast(
                tf!("Não foi possível abrir: {err}", "Could not open: {err}"),
                ToastKind::Error,
            );
        }
    }

    pub fn open_selected(&mut self) {
        if self.selected.len() == 1 {
            let selected = self
                .selection()
                .next()
                .map(|i| (i.full_path.clone(), i.is_directory));
            if let Some((path, dir)) = selected {
                self.open_path(path, dir);
            }
        } else {
            for item in self.selection().filter(|i| !i.is_directory).take(16) {
                let _ = crate::platform::desktop::open_with_default_app(&item.full_path);
            }
        }
    }

    /// Recarrega a pasta mantendo a seleção atual (por caminho).
    pub fn reload_keep_selection(&mut self) {
        self.restore_offset = self.saved_offset();
        // Outra recarga antes de os itens chegarem: vale a seleção que a primeira guardou.
        let previous = (!self.ctrl.state.is_loading).then(|| self.ctrl.state.all_items.clone());
        self.ctrl.reload();
        if let Some(mut items) = previous {
            // A leitura já começou. Se ninguém mais usa a lista antiga, transfira
            // os caminhos sem alocar uma segunda cópia de cada nome após Ctrl+A.
            self.reselect = if let Some(items) = Arc::get_mut(&mut items) {
                self.selected
                    .iter()
                    .filter_map(|&i| {
                        items
                            .get_mut(i)
                            .map(|item| std::mem::take(&mut item.full_path))
                    })
                    .collect()
            } else {
                self.selected
                    .iter()
                    .filter_map(|&i| items.get(i).map(|item| item.full_path.clone()))
                    .collect()
            };
        }
        self.selected.clear();
        self.selection_totals_cache.set(None);
    }

    pub fn select_all(&mut self) {
        self.clear_selection_cache();
        self.nav_focus = None;
        let st = &self.ctrl.state;
        self.selected = if st.visible.len() == st.all_items.len() {
            // Sem filtro a ordem visual é apenas uma permutação dos índices.
            (0..st.all_items.len()).collect()
        } else {
            st.visible.iter().copied().collect()
        };
    }

    /// Abrir e fechar o formulário sem pesquisar não altera o filtro do Explorador.
    pub(in crate::gui) fn exit_advanced_search(&mut self) {
        if self.ctrl.state.active_tab().active_search_request.is_some() {
            self.exit_search();
        }
    }

    pub(in crate::gui) fn exit_search(&mut self) {
        self.search_debounce = None;
        self.search.replace_text("");
        self.ctrl.clear_search();
        self.reselect = Vec::new();
        self.clear_selection();
    }

    /// Esc e Parar desfazem também o que ainda está esperando o fim da digitação.
    pub(super) fn cancel_search_input(&mut self) {
        self.search_debounce = None;
        if self.ctrl.state.active_tab().active_search_request.is_some() {
            self.search
                .replace_text(&self.ctrl.state.active_tab().search_text);
            if self.ctrl.state.is_searching {
                self.ctrl.cancel_search();
            }
        } else if self.ctrl.state.is_searching {
            self.search.replace_text("");
            self.ctrl.cancel_search();
            self.clear_selection();
        } else if !self.ctrl.state.active_tab().search_text.is_empty() {
            self.exit_search();
        } else {
            self.search.replace_text("");
        }
    }

    pub(super) fn apply_search_input(&mut self) {
        if self.search.text != self.ctrl.state.active_tab().search_text {
            let text = self.search.text.clone();
            self.ctrl.set_search_text(text);
            self.clear_selection();
        }
    }

    /// Seleção estilo explorador: clique simples, Ctrl (alternar) e Shift (intervalo).
    pub fn select_row(&mut self, row: usize, shift: bool, ctrl: bool) {
        self.clear_selection_cache();
        let Some(&idx) = self.ctrl.state.visible.get(row) else {
            return;
        };
        self.nav_focus = None;
        if shift {
            let anchor = self.anchor_row.unwrap_or(row);
            let (a, b) = if anchor <= row {
                (anchor, row)
            } else {
                (row, anchor)
            };
            let rows = self.ctrl.state.visible.iter().skip(a).take(b - a + 1);
            if ctrl {
                self.selected.extend(rows);
            } else {
                // De uma vez: com a tecla repetindo em listas enormes, item a item a janela trava.
                self.selected = rows.copied().collect();
            }
        } else if ctrl {
            if !self.selected.remove(&idx) {
                self.selected.insert(idx);
            }
            self.anchor_row = Some(row);
        } else {
            self.selected.clear();
            self.selected.insert(idx);
            self.anchor_row = Some(row);
        }
        self.cursor_row = Some(row);
        if self.rename.is_some_and(|i| i != idx) {
            self.rename = None;
        }
    }

    // ───────────────────────────── abas ─────────────────────────────

    pub fn open_tab(&mut self, path: PathBuf) {
        self.ctrl.state.open_new_tab(path);
        self.ctrl.reload();
        self.after_navigation();
    }

    pub fn close_tab(&mut self, idx: usize) {
        // Fechar uma aba em segundo plano não precisa refazer a pesquisa ativa.
        let active = idx == self.ctrl.state.active_tab_index();
        if self.ctrl.state.close_tab(idx) && active {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if self.ctrl.state.switch_tab(idx) {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    pub(super) fn cycle_tab(&mut self, delta: isize) {
        if self.ctrl.state.cycle_tab(delta) {
            self.ctrl.reload();
            self.after_navigation();
        }
    }

    /// Guarda as abas abertas e a aba ativa para reabrir na próxima sessão (só realoca se mudou).
    pub fn remember_session(&mut self) {
        let st = &mut self.ctrl.state;
        let unchanged = st.settings.last_active_tab == st.active_tab_index()
            && st.settings.last_tabs.len() == st.tabs().len()
            && st
                .settings
                .last_tabs
                .iter()
                .zip(st.tabs())
                .all(|(saved, tab)| Path::new(saved) == tab.current_path);
        if !unchanged {
            st.settings.last_tabs = st
                .tabs()
                .iter()
                .map(|t| t.current_path.to_string_lossy().into_owned())
                .collect();
            st.settings.last_active_tab = st.active_tab_index();
        }
    }
}
