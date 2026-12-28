//! Estado do aplicativo: pasta aberta, abas, seleção visível, operações e preferências.
mod event;
mod operation;

use std::path::PathBuf;
use std::sync::Arc;

pub use self::event::UiEvent;
pub use self::operation::{
    OperationKind, OperationTask, Transfer, TransferChange, TransferConflict,
};
use super::search_service::{FileSearchProgress, FileSearchResult};
use super::settings_store;
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{ExplorerItem, Place, SortColumn};
use crate::core::network_models::MountedNetworkShare;
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::SearchRequest;
use crate::core::search_results::ResultRows;
use crate::core::settings::ExplorerSettings;
use crate::platform::StorageVolume;

#[derive(Debug, Clone)]
pub struct TabState {
    pub id: u64,
    pub current_path: PathBuf,
    pub back_stack: Vec<PathBuf>,
    pub forward_stack: Vec<PathBuf>,
    pub search_text: String,
    pub active_search_request: Option<SearchRequest>,
    pub sort_column: SortColumn,
    pub sort_ascending: bool,
}

impl TabState {
    fn new(id: u64, current_path: PathBuf, sort_column: SortColumn, sort_ascending: bool) -> Self {
        Self {
            id,
            current_path,
            sort_column,
            sort_ascending,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            search_text: String::new(),
            active_search_request: None,
        }
    }
}

/// 100% UI-agnostic application state.
pub struct AppState {
    pub settings: ExplorerSettings,
    pub config_path: PathBuf,
    /// Thread que grava as preferências; sem ela, grava direto.
    pub(crate) settings_writer: Option<settings_store::SettingsWriter>,
    pub favorites: Vec<Place>,
    pub storage_volumes: Vec<StorageVolume>,

    /// Todos os itens carregados (pasta atual ou resultado de pesquisa).
    pub all_items: Arc<Vec<ExplorerItem>>,
    /// Índices visíveis em `all_items`, já filtrados e ordenados (sem clonar itens).
    pub visible: Arc<Vec<usize>>,
    pub result_rows: ResultRows,
    /// Ordem da lista da pesquisa avançada, à parte da do Explorador.
    pub result_order: (SortColumn, bool),
    pub dir_count: usize,
    pub file_count: usize,
    pub visible_bytes: u64,

    pub last_search_result: Option<FileSearchResult>,
    pub search_progress: Option<FileSearchProgress>,

    pub show_hidden: bool,

    pub is_loading: bool,
    pub is_searching: bool,
    pub load_version: u64,
    pub load_started: Option<std::time::Instant>,
    pub last_load_elapsed: Option<std::time::Duration>,
    pub nav_cancel: Option<CancelToken>,

    pub close_after_cancel: bool,
    pub operations: Vec<OperationTask>,
    pub next_operation_id: u64,

    tabs: Vec<TabState>,
    active_tab_index: usize,
    next_tab_id: u64,

    pub clipboard_paths: Vec<PathBuf>,
    pub status: String,

    pub next_tree_node_id: u64,
    pub mounted_network_shares: Vec<MountedNetworkShare>,
    pub last_storage_signature: u64,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self::with_settings(settings_store::load_with_path())
    }

    pub(crate) fn with_settings((settings, config_path): (ExplorerSettings, PathBuf)) -> Self {
        let home = crate::platform::paths::home_dir();
        let mut favorites = Vec::new();
        let mut seen_favs = std::collections::HashSet::new();
        for fav in &settings.favorites {
            let p = PathBuf::from(fav);
            if seen_favs.insert(p.clone()) {
                let name = crate::core::models::folder_display_name(&p);
                favorites.push(Place { name, path: p });
            }
        }
        crate::core::models::sort_places_ci(&mut favorites);

        Self {
            settings,
            config_path,
            settings_writer: None,
            favorites,
            storage_volumes: Vec::new(),
            all_items: Arc::default(),
            visible: Arc::default(),
            result_rows: ResultRows::default(),
            result_order: (SortColumn::Location, true),
            dir_count: 0,
            file_count: 0,
            visible_bytes: 0,
            last_search_result: None,
            search_progress: None,
            show_hidden: false,
            is_loading: false,
            is_searching: false,
            load_version: 0,
            load_started: None,
            last_load_elapsed: None,
            nav_cancel: None,
            close_after_cancel: false,
            operations: Vec::new(),
            next_operation_id: 1,
            tabs: vec![TabState::new(1, home, SortColumn::Name, true)],
            active_tab_index: 0,
            next_tab_id: 2,
            clipboard_paths: Vec::new(),
            status: t!("Pronto para explorar", "Ready to explore").to_string(),
            next_tree_node_id: 1,
            mounted_network_shares: Vec::new(),
            last_storage_signature: 0,
        }
    }

    /// Item visível na posição `row` (após filtro e ordenação).
    pub fn visible_item(&self, row: usize) -> Option<&ExplorerItem> {
        self.visible.get(row).and_then(|&i| self.all_items.get(i))
    }

    pub fn alloc_tree_node_id(&mut self) -> u64 {
        let id = self.next_tree_node_id;
        self.next_tree_node_id += 1;
        id
    }

    pub fn alloc_operation_id(&mut self) -> u64 {
        let id = self.next_operation_id;
        self.next_operation_id += 1;
        id
    }

    pub fn active_operation_count(&self) -> usize {
        self.operations.iter().filter(|t| t.is_running).count()
    }

    pub fn has_running_operations(&self) -> bool {
        self.operations.iter().any(|t| t.is_running)
    }

    pub fn operation_mut(&mut self, id: u64) -> Option<&mut OperationTask> {
        self.operations.iter_mut().find(|t| t.id == id)
    }

    pub fn remove_operation(&mut self, id: u64) {
        self.operations.retain(|t| t.id != id || t.is_running);
    }

    pub fn clear_finished_operations(&mut self) {
        self.operations.retain(|t| t.is_running);
    }

    pub fn cancel_operation(&self, id: u64) {
        if let Some(task) = self.operations.iter().find(|t| t.id == id)
            && let Some(ref c) = task.cancel
        {
            c.cancel();
        }
    }

    pub fn cancel_all_operations(&self) {
        for task in &self.operations {
            if task.is_running
                && let Some(ref c) = task.cancel
            {
                c.cancel();
            }
        }
    }

    // A lista sempre tem pelo menos uma aba. Só os métodos abaixo mudam a lista e seu índice.
    pub fn tabs(&self) -> &[TabState] {
        &self.tabs
    }

    pub fn active_tab_index(&self) -> usize {
        self.active_tab_index
    }

    pub fn active_tab(&self) -> &TabState {
        &self.tabs[self.active_tab_index]
    }

    pub fn active_tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab_index]
    }

    pub fn open_new_tab(&mut self, path: PathBuf) -> usize {
        let current = self.active_tab();
        let tab = TabState::new(
            self.next_tab_id,
            path,
            current.sort_column,
            current.sort_ascending,
        );
        self.next_tab_id += 1;
        self.tabs.push(tab);
        self.active_tab_index = self.tabs.len() - 1;
        self.active_tab_index
    }

    pub fn switch_tab(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active_tab_index {
            return false;
        }
        self.active_tab_index = index;
        true
    }

    pub fn close_tab(&mut self, index: usize) -> bool {
        if self.tabs.len() <= 1 || index >= self.tabs.len() {
            return false;
        }
        self.tabs.remove(index);
        if self.active_tab_index >= self.tabs.len() {
            self.active_tab_index = self.tabs.len() - 1;
        } else if index < self.active_tab_index {
            self.active_tab_index -= 1;
        }
        true
    }

    /// Move a aba inteira, mantendo a mesma pasta ativa mesmo se outra aba passar por ela.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return false;
        }
        let active = self.active_tab().id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab_index = self.tabs.iter().position(|t| t.id == active).unwrap();
        true
    }

    pub fn cycle_tab(&mut self, delta: isize) -> bool {
        let len = self.tabs.len();
        if len <= 1 {
            return false;
        }
        let next = ((self.active_tab_index as isize + delta).rem_euclid(len as isize)) as usize;
        self.switch_tab(next)
    }

    pub fn is_favorite(&self) -> bool {
        self.favorites
            .iter()
            .any(|f| f.path == self.active_tab().current_path)
    }

    pub fn save_settings(&mut self) {
        // A interface vê os mesmos valores normalizados que vão para o disco.
        self.settings.normalize();
        if let Some(writer) = &self.settings_writer
            && writer.send(self.settings.clone())
        {
            return;
        }
        let result = settings_store::save_with_path(&mut self.settings);
        self.settings_saved(result);
    }

    /// Resultado de uma gravação: o caminho em uso ou o erro na barra de status.
    pub fn settings_saved(&mut self, result: std::io::Result<PathBuf>) {
        match result {
            Ok(path) => self.config_path = path,
            Err(err) => {
                self.status = tf!(
                    "Não foi possível salvar preferências: {err}",
                    "Could not save preferences: {err}"
                )
            }
        }
    }

    /// Espera a última gravação (ao fechar); depois as preferências são gravadas direto.
    pub fn finish_settings_writer(&mut self) {
        if let Some(writer) = self.settings_writer.take() {
            writer.finish();
        }
    }

    pub(super) fn prepare_visible(
        items: &[ExplorerItem],
        matcher: Option<&FileSearchMatcher>,
        order: (SortColumn, bool),
    ) -> Vec<usize> {
        use rayon::prelude::*;
        let indices = 0..items.len();
        let mut visible: Vec<_> = match matcher {
            None => indices.collect(),
            Some(m) if items.len() > 50_000 => indices
                .into_par_iter()
                .filter(|&i| m.matches(&items[i].name))
                .collect(),
            Some(m) => indices.filter(|&i| m.matches(&items[i].name)).collect(),
        };
        crate::core::models::sort_indices(items, &mut visible, order.0, order.1);
        visible
    }

    pub fn recompute_visible(&mut self) {
        let tab = self.active_tab();
        let filter = (tab.active_search_request.is_none()
            && !self.settings.search_subfolders
            && !tab.search_text.trim().is_empty())
        .then(|| FileSearchMatcher::compile(Some(&tab.search_text), false));
        self.visible = Arc::new(Self::prepare_visible(
            &self.all_items,
            filter.as_ref(),
            (tab.sort_column, tab.sort_ascending),
        ));
        self.update_counts();
    }

    pub(super) fn apply_visible(
        &mut self,
        visible: Vec<usize>,
        order: (SortColumn, bool),
        filter: Option<&str>,
    ) {
        let tab = self.active_tab();
        if (tab.sort_column, tab.sort_ascending) == order
            && filter.is_none_or(|f| f == tab.search_text)
        {
            self.visible = Arc::new(visible);
            self.update_counts();
        } else {
            self.recompute_visible();
        }
    }

    pub(super) fn update_counts(&mut self) {
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        for &i in self.visible.iter() {
            let it = &self.all_items[i];
            if it.is_directory {
                dirs += 1;
            } else {
                bytes += it.size;
            }
        }
        self.dir_count = dirs;
        self.file_count = self.visible.len() - dirs;
        self.visible_bytes = bytes;
    }
}

#[cfg(test)]
mod tests;
