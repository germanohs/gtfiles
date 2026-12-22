use crate::app::search_service::{FileSearchProgress, FileSearchResult};
use crate::app::settings_store;
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{ExplorerItem, Place, SortColumn};
use crate::core::network_models::MountedNetworkShare;
use crate::core::operation_progress::{CancelToken, OperationProgress, OperationResult};
use crate::core::search_query::SearchRequest;
use crate::core::search_results::ResultRows;
use crate::core::settings::{ExplorerSettings, OperationProfile};
use crate::platform::StorageVolume;
use jiff::Timestamp;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Copy,
    Move,
    Delete,
    RootCopy,
    RootMove,
    RootDelete,
    ArchiveCompress,
    ArchiveExtract,
}

/// Represents a single concurrent background file operation (copy, delete, root, or 7-Zip).
#[derive(Debug, Clone)]
pub struct OperationTask {
    pub id: u64,
    pub kind: OperationKind,
    pub summary: String,
    pub profile: OperationProfile,
    pub cancel: Option<CancelToken>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub progress: Option<OperationProgress>,
    pub simple_percent: Option<u8>,
    pub status_text: String,
    pub is_running: bool,
    pub error_count: usize,
    /// Primeiras mensagens de erro (limitadas) para exibição no painel de operações.
    pub error_samples: Vec<String>,
    pub destination: Option<PathBuf>,
}

impl OperationTask {
    pub fn is_cancelling(&self) -> bool {
        self.is_running
            && self
                .cancel
                .as_ref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
    }

    pub fn is_indeterminate(&self) -> bool {
        if !self.is_running {
            return false;
        }
        if let Some(ref p) = self.progress {
            return p.is_indeterminate();
        }
        match self.kind {
            OperationKind::RootCopy | OperationKind::RootMove | OperationKind::RootDelete => true,
            OperationKind::ArchiveCompress | OperationKind::ArchiveExtract => {
                self.simple_percent.is_none_or(|pct| pct == 0)
            }
            OperationKind::Copy | OperationKind::Move | OperationKind::Delete => true,
        }
    }
}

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

#[derive(Debug, Clone)]
pub struct TreeNodeData {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub name: String,
    pub tooltip: String,
    pub loaded: bool,
    pub is_placeholder: bool,
    pub device_path: Option<PathBuf>,
    pub parent_disk: Option<PathBuf>,
    pub is_removable: bool,
    pub is_encrypted: bool,
    pub is_system_root: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

/// A operação ainda não escreveu nada. A escolha do usuário decidirá como prosseguir.
#[derive(Debug)]
pub struct TransferConflict {
    pub paths: Vec<PathBuf>,
    pub target: PathBuf,
    pub kind: Transfer,
    pub as_root: bool,
    pub conflicts: Vec<String>,
}

/// Raízes publicadas pelo motor, prontas para uma única ação de desfazer.
#[derive(Debug)]
pub enum TransferChange {
    Copied(Vec<PathBuf>),
    /// Pasta de origem → pares (caminho original, destino efetivo).
    Moved(std::collections::BTreeMap<PathBuf, Vec<(PathBuf, PathBuf)>>),
}

/// Messages sent from background worker threads back to any UI main thread.
pub enum UiEvent {
    DirectoryPreview {
        version: u64,
        items: Vec<ExplorerItem>,
    },
    DirectoryLoaded {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        watch: Option<super::directory::Watch>,
        prepared: (Vec<usize>, (SortColumn, bool), String),
        version: u64,
        items: Vec<ExplorerItem>,
        status: String,
    },
    DirectoryLoadFailed {
        version: u64,
        message: String,
    },
    AdvancedSearchProgress {
        version: u64,
        progress: FileSearchProgress,
        literal: bool,
    },
    AdvancedSearchFinished {
        result_rows: ResultRows,
        items: Vec<ExplorerItem>,
        visible: Vec<usize>,
        order: (SortColumn, bool),
        version: u64,
        result: FileSearchResult,
        literal: bool,
    },
    OperationProgress {
        version: u64,
        progress: OperationProgress,
    },
    TransferBlocked {
        id: u64,
        reason: Result<TransferConflict, String>,
    },
    OperationFinished {
        version: u64,
        result: OperationResult,
        change: Option<TransferChange>,
    },
    ArchiveProgress {
        id: u64,
        percent: u8,
        label: String,
    },
    ArchiveFinished {
        id: u64,
        status: String,
        dialog_error: Option<String>,
    },
    TreeChildrenLoaded {
        node_id: u64,
        children: Vec<TreeNodeData>,
        error: Option<String>,
    },
    VolumeMounted {
        label: String,
        mount_point: PathBuf,
    },
    VolumeMountFailed {
        label: String,
        message: String,
    },
    VolumeUnmounted {
        label: String,
        ejected: bool,
    },
    VolumeUnmountFailed {
        label: String,
        message: String,
    },
    NetworkConnected {
        label: String,
        mount_point: PathBuf,
    },
    NetworkConnectFailed {
        label: String,
        message: String,
    },
    NetworkDisconnected {
        label: String,
    },
    NetworkDisconnectFailed {
        label: String,
        message: String,
    },
    SidebarUnchanged,
    SidebarRefreshed {
        sig: u64,
        storage_volumes: Vec<StorageVolume>,
        mounted_network_shares: Vec<MountedNetworkShare>,
        notify_hotplug: bool,
    },
    DirectoryTreeExported {
        status: String,
        dialog_error: Option<String>,
    },
    SearchResultsExported {
        status: String,
        error: Option<String>,
    },
    RootOperationFinished {
        id: u64,
        status: String,
        dialog_error: Option<String>,
        refresh: bool,
    },
    /// Resultado da gravação das preferências em segundo plano.
    SettingsSaved(std::io::Result<PathBuf>),
}

/// 100% UI-agnostic application state (egui frontend in v4; any future frontend).
pub struct AppState {
    pub settings: ExplorerSettings,
    pub config_path: PathBuf,
    /// Thread que grava as preferências; sem ela, grava direto.
    pub(crate) settings_writer: Option<settings_store::SettingsWriter>,
    pub places: Vec<Place>,
    pub favorites: Vec<Place>,
    pub storage_volumes: Vec<StorageVolume>,

    /// Todos os itens carregados (pasta atual ou resultado de pesquisa).
    pub all_items: Arc<Vec<ExplorerItem>>,
    /// Índices visíveis em `all_items`, já filtrados e ordenados (sem clonar itens).
    pub visible: Arc<Vec<usize>>,
    pub result_rows: ResultRows,
    pub dir_count: usize,
    pub file_count: usize,
    pub visible_bytes: u64,

    pub last_search_result: Option<FileSearchResult>,
    pub search_progress: Option<crate::app::search_service::FileSearchProgress>,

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
        let places = crate::platform::paths::default_places();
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
            places,
            favorites,
            storage_volumes: Vec::new(),
            all_items: Arc::default(),
            visible: Arc::default(),
            result_rows: ResultRows::default(),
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
mod tests {
    use super::*;

    fn dummy_task(id: u64, kind: OperationKind, is_running: bool) -> OperationTask {
        OperationTask {
            id,
            kind,
            summary: format!("task {id}"),
            profile: OperationProfile {
                scanners: 4,
                workers: 4,
                refresh_interval_seconds: 1,
            },
            cancel: Some(CancelToken::new()),
            started_at: Timestamp::now(),
            finished_at: (!is_running).then(Timestamp::now),
            progress: None,
            simple_percent: None,
            status_text: String::new(),
            is_running,
            error_count: 0,
            error_samples: Vec::new(),
            destination: None,
        }
    }

    #[test]
    fn multitask_operation_helpers_manage_concurrent_tasks() {
        let mut st = AppState::new();
        assert!(!st.has_running_operations());

        let id1 = st.alloc_operation_id();
        let id2 = st.alloc_operation_id();
        let id3 = st.alloc_operation_id();
        assert_ne!(id1, id2);
        assert_ne!(id2, id3);

        st.operations
            .push(dummy_task(id1, OperationKind::Copy, true));
        st.operations
            .push(dummy_task(id2, OperationKind::Copy, true));
        st.operations
            .push(dummy_task(id3, OperationKind::ArchiveCompress, false));

        assert_eq!(st.active_operation_count(), 2);
        assert!(st.has_running_operations());

        st.cancel_operation(id1);
        assert!(st.operations[0].is_cancelling());
        assert!(!st.operations[1].is_cancelling());

        st.cancel_all_operations();
        assert!(st.operations[1].is_cancelling());

        // Removing a running task is a no-op; finished tasks can be removed or cleared.
        st.remove_operation(id1);
        assert_eq!(st.operations.len(), 3);
        st.remove_operation(id3);
        assert_eq!(st.operations.len(), 2);

        if let Some(t) = st.operation_mut(id1) {
            t.is_running = false;
        }
        st.clear_finished_operations();
        assert_eq!(st.operations.len(), 1);
        assert_eq!(st.operations[0].id, id2);
    }

    #[test]
    fn tabs_manage_independent_paths_and_history() {
        let mut st = AppState::new();
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_index, 0);

        st.active_tab_mut().current_path = PathBuf::from("/tmp/a");
        st.active_tab_mut().back_stack.push(PathBuf::from("/tmp"));
        let idx1 = st.open_new_tab(PathBuf::from("/tmp/b"));
        assert_eq!(idx1, 1);
        assert_eq!(st.tabs.len(), 2);
        assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/b"));
        assert!(st.active_tab().back_stack.is_empty());

        assert!(st.switch_tab(0));
        assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/a"));
        assert_eq!(st.active_tab().back_stack, vec![PathBuf::from("/tmp")]);

        assert!(st.cycle_tab(1));
        assert_eq!(st.active_tab_index, 1);
        assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/b"));

        assert!(st.close_tab(1));
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_index, 0);
        assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/a"));
        assert!(!st.close_tab(0));
    }

    #[test]
    fn tabs_keep_search_sort_and_history_when_an_earlier_tab_closes() {
        let mut st = AppState::with_settings(Default::default());
        let tab = st.active_tab_mut();
        tab.search_text = "original".to_owned();
        tab.sort_ascending = false;
        tab.active_search_request = Some(SearchRequest::default());
        st.open_new_tab("second".into());
        assert!(st.active_tab().search_text.is_empty());
        assert!(st.active_tab().active_search_request.is_none());
        assert!(!st.active_tab().sort_ascending);
        st.open_new_tab("third".into());
        st.active_tab_mut().forward_stack.push("next".into());
        assert!(st.close_tab(1));
        assert_eq!(st.active_tab_index(), 1);
        assert_eq!(st.active_tab().forward_stack, vec![PathBuf::from("next")]);
        assert!(st.switch_tab(0));
        assert_eq!(st.active_tab().search_text, "original");
        assert!(st.active_tab().active_search_request.is_some());
        assert!(st.active_tab().forward_stack.is_empty());
        assert!(!st.switch_tab(2));
    }
}
