use super::directory::read_directory;
pub use super::directory::read_directory_parallel;
use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::app::file_operations::{
    CopyConflictMode, FileOperationService, run_root_copy, run_root_delete, run_root_move,
    safe_rename,
};
use crate::app::search_service::{FileSearchService, export_directory_tree};
use crate::app::state::{AppState, OperationKind, OperationTask, TreeNodeData, UiEvent};
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{
    ExplorerItem, Place, SortColumn, folder_display_name, format_elapsed_precise, format_integer,
    sort_places_ci,
};
use crate::core::network_models::{
    MountedNetworkShare, NetworkBookmark, NetworkConnectRequest, parse_network_uri,
};
use crate::core::operation_progress::{CancelToken, OperationPhase};
use crate::core::paths::{expand_address, normalize_lexical};
use crate::core::search_query::{CompiledSearchQuery, SearchRequest};
use crate::core::settings::OperationProfile;
use crate::platform::{network, storage};
use jiff::Timestamp;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, mpsc};
use std::thread;
use std::time::Instant;

/// Result of applying background `UiEvent`s onto `ExplorerController`.
#[derive(Debug, Default)]
pub struct EventOutcome {
    pub dialog_error: Option<(String, String)>,
    pub should_close_window: bool,
    pub reload_directory: bool,
    pub refresh_sidebar: bool,
    pub navigate_to: Option<PathBuf>,
    pub tree_children_loaded: Vec<(u64, Vec<TreeNodeData>, Option<String>)>,
    pub directory_loaded: bool,
    /// A pasta pedida não pôde ser lida (permissão, removida…): mensagem para a interface.
    pub load_failed: Option<String>,
    pub search_finished: bool,
    pub operations_finished: Vec<u64>,
}

type Notifier = Arc<dyn Fn() + Send + Sync>;

/// Canal de eventos que também "acorda" a interface (ex.: `egui::Context::request_repaint`)
/// a cada mensagem — a UI fica 100% ociosa (0% CPU) quando nada acontece.
#[derive(Clone)]
pub struct EventSender {
    tx: mpsc::Sender<UiEvent>,
    notifier: Arc<RwLock<Option<Notifier>>>,
}

impl EventSender {
    #[expect(
        clippy::result_large_err,
        reason = "Preserva o tipo de erro público do canal de eventos"
    )]
    pub fn send(&self, ev: UiEvent) -> Result<(), mpsc::SendError<UiEvent>> {
        self.tx.send(ev)?;
        if let Ok(guard) = self.notifier.read()
            && let Some(n) = guard.as_ref()
        {
            n();
        }
        Ok(())
    }

    /// O trabalho pode publicar prévias pelo canal. Ao cancelar, ele pode
    /// omitir o evento final que substituiria uma listagem mais recente.
    fn spawn(
        &self,
        name: &str,
        run: impl FnOnce(EventSender) -> Option<UiEvent> + Send + 'static,
    ) -> std::io::Result<()> {
        let tx = self.clone();
        thread::Builder::new().name(name.into()).spawn(move || {
            if let Some(event) = run(tx.clone()) {
                let _ = tx.send(event);
            }
        })?;
        Ok(())
    }
}

enum FileAction {
    Copy(PathBuf, CopyConflictMode),
    Move(PathBuf, CopyConflictMode),
    Delete,
}

impl FileAction {
    fn destination(&self) -> Option<PathBuf> {
        match self {
            Self::Copy(path, _) | Self::Move(path, _) => Some(path.clone()),
            Self::Delete => None,
        }
    }
}

/// UI-agnostic application controller.
/// Drives navigation, directory loading, search, copy/delete/root operations,
/// 7-Zip archives, storage volumes, and network shares for any UI frontend.
pub struct ExplorerController {
    pub state: AppState,
    tx: EventSender,
    rx: mpsc::Receiver<UiEvent>,
    cache: super::directory::Cache,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    watch: Option<super::directory::Watch>,
    pending_nav: Option<(u64, PathBuf, Vec<PathBuf>, Vec<PathBuf>)>,
}

impl Default for ExplorerController {
    fn default() -> Self {
        Self::new()
    }
}

fn directory_counts(dirs: usize, files: usize) -> String {
    tf!(
        "{} pastas · {} arquivos",
        "{} folders · {} files",
        format_integer(dirs as u64),
        format_integer(files as u64)
    )
}

fn valid_entry_name(trimmed: &str) -> bool {
    !(trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0'))
}

impl ExplorerController {
    pub fn new() -> Self {
        Self::from_state(AppState::new())
    }

    pub(crate) fn from_state(state: AppState) -> Self {
        let (tx, rx) = mpsc::channel();
        let tx = EventSender {
            tx,
            notifier: Arc::new(RwLock::new(None)),
        };
        let mut ctrl = Self {
            state,
            tx,
            rx,
            pending_nav: None,
            cache: Default::default(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            watch: None,
        };
        ctrl.reload();
        ctrl.refresh_sidebar_data();
        ctrl
    }

    /// Registers a callback invoked (from any thread) whenever a background event is queued.
    pub fn set_notifier(&self, f: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut g) = self.tx.notifier.write() {
            *g = Some(Arc::new(f));
        }
    }

    pub fn sender(&self) -> EventSender {
        self.tx.clone()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn directory_changed(&mut self) -> bool {
        !self.state.is_loading
            && !self.state.has_running_operations()
            && self.watch.as_mut().is_some_and(|w| w.changed())
    }

    pub fn poll_storage_hotplug(&mut self) -> bool {
        let sig = storage::storage_state_signature();
        if sig != self.state.last_storage_signature {
            self.update_sidebar(sig);
            return true;
        }
        false
    }

    pub fn refresh_sidebar_data(&mut self) {
        self.update_sidebar(storage::storage_state_signature());
    }

    fn update_sidebar(&mut self, sig: u64) {
        self.state.last_storage_signature = sig;
        thread::scope(|scope| {
            let volumes = scope.spawn(storage::list_storage_volumes);
            self.state.mounted_network_shares = network::list_mounted_network_shares();
            self.state.storage_volumes = volumes.join().unwrap_or_default();
        });
    }

    pub fn navigate_address(&mut self, raw: &str) -> Option<NetworkConnectRequest> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(net_req) = parse_network_uri(trimmed) {
            return Some(net_req);
        }
        let home = crate::platform::paths::home_dir();
        let path = expand_address(trimmed, &home, &self.state.current_path);
        self.navigate(path, true);
        None
    }

    pub fn navigate(&mut self, path: PathBuf, remember: bool) {
        let full = normalize_lexical(&path);
        // read_dir on the worker is authoritative, including slow network mounts.
        let old = self.history();
        if !self.state.is_loading
            && self.state.search_text.is_empty()
            && self.state.active_search_request.is_none()
        {
            self.cache.remember(
                &self.state.current_path,
                self.state.show_hidden,
                std::mem::take(&mut self.state.all_items),
            );
        }
        if remember && full != self.state.current_path {
            let prev = self.state.current_path.clone();
            self.state.back_stack.push(prev);
            self.state.forward_stack.clear();
            // Histórico limitado: navegação infinita não consome memória sem fim.
            if self.state.back_stack.len() > 256 {
                self.state.back_stack.drain(..64);
            }
        }
        self.state.current_path = full.clone();
        self.state.active_search_request = None;
        self.state.last_search_result = None;
        self.state.search_text.clear();
        self.state.simple_matcher = FileSearchMatcher::compile(None, false);
        let cached = self.cache.take(&full, self.state.show_hidden);
        self.load_directory(full);
        if let Some(items) = cached {
            self.state.all_items = items;
            self.state.recompute_visible();
        }
        self.pending_nav = Some(old);
    }

    fn history(&self) -> (u64, PathBuf, Vec<PathBuf>, Vec<PathBuf>) {
        let s = &self.state;
        (
            s.load_version + 1,
            s.current_path.clone(),
            s.back_stack.clone(),
            s.forward_stack.clone(),
        )
    }

    pub fn revert_failed_navigation(&mut self) -> bool {
        let Some((version, path, back, forward)) = self.pending_nav.take() else {
            return false;
        };
        if self.state.load_version != version || self.state.current_path == path {
            return false;
        }
        self.state.back_stack = back;
        self.state.forward_stack = forward;
        self.state.current_path = path;
        self.reload();
        true
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.state.back_stack.pop() {
            let current = self.state.current_path.clone();
            self.navigate(prev, false);
            self.state.forward_stack.push(current);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.state.forward_stack.pop() {
            let current = self.state.current_path.clone();
            self.navigate(next, false);
            self.state.back_stack.push(current);
        }
    }

    pub fn go_up(&mut self) {
        if let Some(parent) = self.state.current_path.parent().map(Path::to_path_buf) {
            self.navigate(parent, true);
        }
    }

    pub fn reload(&mut self) {
        let path = self.state.current_path.clone();
        self.load_directory(path);
    }

    pub fn set_show_hidden(&mut self, show: bool) {
        if self.state.show_hidden != show {
            self.state.show_hidden = show;
            self.reload();
        }
    }

    pub fn set_search_subfolders(&mut self, enabled: bool) {
        if self.state.settings.search_subfolders != enabled {
            self.state.settings.search_subfolders = enabled;
            if !self.state.search_text.trim().is_empty()
                || self.state.active_search_request.is_some()
            {
                self.reload();
            }
        }
    }

    pub fn set_search_text(&mut self, text: String) {
        self.state.simple_matcher = FileSearchMatcher::compile(Some(&text), false);
        self.state.search_text = text;
        if self.state.active_search_request.is_some() || self.state.settings.search_subfolders {
            self.reload();
        } else {
            self.state.recompute_visible();
            let text = self.state.search_text.trim();
            self.state.status = if text.is_empty() {
                directory_counts(self.state.dir_count, self.state.file_count)
            } else {
                tf!(
                    "{} item(ns) encontrado(s) para \"{}\"",
                    "{} item(s) found for \"{}\"",
                    format_integer(self.state.visible.len() as u64),
                    text
                )
            };
        }
    }

    pub fn start_advanced_search(&mut self, mut req: SearchRequest) -> Result<(), String> {
        req.search_subfolders = self.state.settings.search_subfolders || req.search_subfolders;
        req.show_hidden = self.state.show_hidden || req.show_hidden;
        let query = CompiledSearchQuery::compile(&req).map_err(|err| err.to_string())?;
        self.state.search_text = req.name_query.clone();
        self.state.simple_matcher = FileSearchMatcher::compile(Some(&req.name_query), false);
        self.state.last_search_result = None;
        self.start_load(self.state.current_path.clone(), Some((req, query)));
        Ok(())
    }

    pub fn cancel_search(&mut self) {
        if let Some(c) = self.state.nav_cancel.take() {
            c.cancel();
        }
        self.state.is_searching = false;
        self.state.is_loading = false;
        self.state.status = t!("Pesquisa cancelada.", "Search canceled.").to_string();
    }

    pub fn clear_search(&mut self) {
        if let Some(c) = self.state.nav_cancel.take() {
            c.cancel();
        }
        self.state.search_text.clear();
        self.state.active_search_request = None;
        self.state.last_search_result = None;
        self.state.search_progress = None;
        self.state.simple_matcher = FileSearchMatcher::compile(None, false);
        self.state.is_searching = false;
        self.reload();
    }

    pub fn toggle_sort(&mut self, col: SortColumn) {
        let asc = if self.state.sort_column == col {
            !self.state.sort_ascending
        } else {
            true
        };
        self.set_sort(col, asc);
    }

    pub fn set_sort(&mut self, col: SortColumn, ascending: bool) {
        self.state.sort_column = col;
        self.state.sort_ascending = ascending;
        crate::models::sort_indices(
            &self.state.all_items,
            &mut self.state.visible,
            col,
            ascending,
        );
    }

    pub fn toggle_favorite(&mut self) {
        let cur = self.state.current_path.clone();
        self.toggle_favorite_path(&cur);
    }

    pub fn toggle_favorite_path(&mut self, cur: &Path) {
        if let Some(pos) = self.state.favorites.iter().position(|f| f.path == cur) {
            self.state.favorites.remove(pos);
            self.state.status = t!("Pasta removida dos favoritos.", "Folder removed from favorites.").to_string();
        } else {
            self.state.favorites.push(Place {
                name: folder_display_name(cur),
                path: cur.to_path_buf(),
                icon_name: "starred-symbolic".to_string(),
            });
            sort_places_ci(&mut self.state.favorites);
            self.state.status = t!("Pasta adicionada aos favoritos.", "Folder added to favorites.").to_string();
        }
        self.persist_favorites();
    }

    pub fn remove_favorite(&mut self, path: &Path) {
        self.state.favorites.retain(|f| f.path != path);
        self.persist_favorites();
    }

    fn persist_favorites(&mut self) {
        self.state.settings.favorites = self
            .state
            .favorites
            .iter()
            .map(|f| f.path.to_string_lossy().into_owned())
            .collect();
        self.state.save_settings();
    }

    pub fn save_network_bookmark(&mut self, bookmark: NetworkBookmark) {
        let normalized = bookmark.normalized();
        let name = normalized.name.clone();
        self.state.settings.upsert_network_bookmark(normalized);
        self.state.save_settings();
        self.state.status = tf!("Conexão de rede salva: {name}", "Network connection saved: {name}");
    }

    pub fn delete_network_bookmark(&mut self, bookmark: &NetworkBookmark) {
        let name = bookmark.name.clone();
        if self.state.settings.remove_network_bookmark(bookmark) {
            self.state.save_settings();
            self.state.status = tf!("Conexão de rede removida: {name}", "Network connection removed: {name}");
        }
    }

    pub fn create_folder(&mut self, name: &str) -> Result<PathBuf, String> {
        let trimmed = name.trim();
        if !valid_entry_name(trimmed) {
            return Err(t!("Nome de pasta inválido.", "Invalid folder name.").to_string());
        }
        let target = self.state.current_path.join(trimmed);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(t!("Já existe um item com esse nome.", "An item with that name already exists.").to_string());
        }
        fs::create_dir(&target).map_err(|err| tf!("Não foi possível criar a pasta: {err}", "Could not create the folder: {err}"))?;
        self.state.status = tf!("Pasta criada: {trimmed}", "Folder created: {trimmed}");
        self.reload();
        Ok(target)
    }

    pub fn create_file(&mut self, name: &str) -> Result<PathBuf, String> {
        let trimmed = name.trim();
        if !valid_entry_name(trimmed) {
            return Err(t!("Nome de arquivo inválido.", "Invalid file name.").to_string());
        }
        let target = self.state.current_path.join(trimmed);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|err| tf!("Não foi possível criar o arquivo: {err}", "Could not create the file: {err}"))?;
        self.state.status = tf!("Arquivo criado: {trimmed}", "File created: {trimmed}");
        self.reload();
        Ok(target)
    }

    pub fn rename_item(&mut self, source: &Path, new_name: &str) -> Result<PathBuf, String> {
        let trimmed = new_name.trim();
        if !valid_entry_name(trimmed) {
            return Err(t!("Nome inválido.", "Invalid name.").to_string());
        }
        let parent = source
            .parent()
            .ok_or_else(|| t!("Não foi possível determinar a pasta pai.", "Could not determine the parent folder.").to_string())?;
        let target = parent.join(trimmed);
        if target == source {
            return Ok(target);
        }
        safe_rename(source, &target).map_err(|err| tf!("Falha ao renomear: {err}", "Failed to rename: {err}"))?;
        self.state.status = tf!("Renomeado para {trimmed}", "Renamed to {trimmed}");
        self.reload();
        Ok(target)
    }

    /// Carrega a pasta (ou pesquisa) em segundo plano.
    ///
    /// v4: pastas enormes têm os metadados lidos em paralelo (todas as threads) e a pesquisa
    /// simples por nome nas subpastas usa a varredura paralela de diretórios.
    pub fn load_directory(&mut self, path: PathBuf) {
        let active = if let Some(mut req) = self.state.active_search_request.clone() {
            req.name_query.clone_from(&self.state.search_text);
            req.search_subfolders |= self.state.settings.search_subfolders;
            req.show_hidden |= self.state.show_hidden;
            match CompiledSearchQuery::compile(&req) {
                Ok(query) => Some((req, query)),
                Err(err) => {
                    self.invalidate_load();
                    self.state.is_loading = false;
                    self.state.is_searching = false;
                    self.state.status = tf!(
                        "Pesquisa por nome inválida: {err}",
                        "Invalid name search: {err}"
                    );
                    return;
                }
            }
        } else {
            None
        };
        self.start_load(path, active);
    }

    fn invalidate_load(&mut self) {
        self.pending_nav = None;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.watch = None;
        }
        if let Some(c) = self.state.nav_cancel.take() {
            c.cancel();
        }
        self.state.load_version += 1;
    }

    fn start_load(&mut self, path: PathBuf, active: Option<(SearchRequest, CompiledSearchQuery)>) {
        self.invalidate_load();
        let version = self.state.load_version;
        let cancel = CancelToken::new();
        self.state.nav_cancel = Some(cancel.clone());
        self.state.is_loading = true;
        self.state.is_searching = active.is_some();
        self.state.search_progress = None;
        self.state.load_started = Some(Instant::now());
        self.state.result_rows = Default::default();
        self.state.all_items = Vec::new();
        self.state.visible = Vec::new();
        self.state.dir_count = 0;
        self.state.file_count = 0;
        self.state.visible_bytes = 0;

        let order = (self.state.sort_column, self.state.sort_ascending);
        let started = if let Some((req, query)) = active {
            self.state.active_search_request = Some(req.clone());
            self.state.status = t!(
                "Pesquisando arquivos com os filtros selecionados…",
                "Searching files with the selected filters…"
            )
            .to_string();
            self.tx.spawn("gt-adv-search", move |tx| {
                let literal = query.is_literal_content();
                let result = FileSearchService::search_compiled(
                    &path,
                    &req,
                    query,
                    cancel,
                    Some(move |progress| {
                        let _ = tx.send(UiEvent::AdvancedSearchProgress {
                            version,
                            progress,
                            literal,
                        });
                    }),
                );
                let mut result = match result {
                    Ok(result) => result,
                    Err(err) => {
                        return Some(UiEvent::DirectoryLoadFailed {
                            version,
                            message: err.to_string(),
                        });
                    }
                };
                let items: Vec<_> = std::mem::take(&mut result.files)
                    .into_iter()
                    .map(ExplorerItem::from)
                    .collect();
                let visible = AppState::prepare_visible(&items, None, order);
                Some(UiEvent::AdvancedSearchFinished {
                    result_rows: crate::search_results::ResultRows::build(&items, &visible),
                    items,
                    visible,
                    order,
                    version,
                    result,
                    literal,
                })
            })
        } else {
            let show_hidden = self.state.show_hidden;
            let search_text = self.state.search_text.clone();
            let filtering = !search_text.trim().is_empty();
            let recursive = self.state.settings.search_subfolders && filtering;
            let matcher = self.state.simple_matcher.clone();
            self.state.status = if recursive {
                t!(
                    "Pesquisando arquivos e pastas nas subpastas…",
                    "Searching files and folders in subfolders…"
                )
            } else {
                t!("Carregando pasta…", "Loading folder…")
            }
            .to_string();

            self.tx.spawn("gt-dir-load", move |tx| {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                let watch = if recursive {
                    None
                } else {
                    super::directory::Watch::start(&path)
                };
                let (items, status) = if recursive {
                    let (items, failures, truncated) =
                        FileSearchService::search_names(path, &matcher, show_hidden, &cancel);
                    if cancel.is_cancelled() && !truncated {
                        return None;
                    }
                    let count = items.len();
                    let status = if truncated {
                        tf!(
                            "Limite de {} itens atingido (resultado parcial) — refine a pesquisa",
                            "Limit of {} items reached (partial result) — refine the search",
                            format_integer(count as u64)
                        )
                    } else if failures > 0 {
                        tf!(
                            "{count} itens · {failures} falhas de leitura",
                            "{count} items · {failures} read failures"
                        )
                    } else {
                        tf!(
                            "{} item(ns) encontrado(s) nas subpastas",
                            "{} item(s) found in subfolders",
                            format_integer(count as u64)
                        )
                    };
                    (items, status)
                } else {
                    let preview = |items| {
                        let _ = tx.send(UiEvent::DirectoryPreview { version, items });
                    };
                    let (items, skipped) =
                        match read_directory(&path, show_hidden, &cancel, Some(preview)) {
                            Ok(result) => result,
                            Err(err) => {
                                return Some(UiEvent::DirectoryLoadFailed {
                                    version,
                                    message: tf!(
                                        "Não foi possível ler a pasta: {err}",
                                        "Could not read the folder: {err}"
                                    ),
                                });
                            }
                        };
                    if cancel.is_cancelled() {
                        return None;
                    }
                    let dirs = items.iter().filter(|item| item.is_directory).count();
                    let mut status = directory_counts(dirs, items.len() - dirs);
                    if skipped > 0 {
                        status.push_str(&tf!(
                            " · {skipped} falhas de leitura",
                            " · {skipped} read failures"
                        ));
                    }
                    (items, status)
                };
                let filter = (filtering && !recursive).then_some(&matcher);
                let visible = AppState::prepare_visible(&items, filter, order);
                Some(UiEvent::DirectoryLoaded {
                    version,
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    watch,
                    prepared: (visible, order, search_text),
                    items,
                    status,
                })
            })
        };
        if let Err(err) = started {
            let _ = self.tx.send(UiEvent::DirectoryLoadFailed {
                version,
                message: err.to_string(),
            });
        }
    }

    pub fn load_tree_children(&self, node_id: u64, path: PathBuf) {
        let show_hidden = self.state.show_hidden;
        let failed = move |err: std::io::Error| UiEvent::TreeChildrenLoaded {
            node_id,
            children: Vec::new(),
            error: Some(err.to_string()),
        };
        if let Err(err) = self.tx.spawn("gt-tree-load", move |_| {
            Some(match super::directory::read_children(&path, show_hidden) {
                Ok(children) => UiEvent::TreeChildrenLoaded {
                    node_id,
                    children,
                    error: None,
                },
                Err(err) => failed(err),
            })
        }) {
            let _ = self.tx.send(failed(err));
        }
    }

    fn background(
        &mut self,
        name: &str,
        run: impl FnOnce(EventSender) -> UiEvent + Send + 'static,
    ) -> bool {
        if let Err(err) = self.tx.spawn(name, move |tx| Some(run(tx))) {
            self.state.status = tf!(
                "Falha ao iniciar a operação: {err}",
                "Failed to start operation: {err}"
            );
            return false;
        }
        true
    }

    fn push_task(
        &mut self,
        kind: OperationKind,
        summary: String,
        cancel: Option<CancelToken>,
        destination: Option<PathBuf>,
        run: impl FnOnce(u64, EventSender, OperationProfile) -> UiEvent + Send + 'static,
    ) -> Option<(u64, OperationProfile)> {
        let id = self.state.alloc_operation_id();
        let deleting = matches!(kind, OperationKind::Delete | OperationKind::RootDelete);
        let profile = self.state.settings.get_operation_profile(deleting);
        let name = match kind {
            OperationKind::Copy => "gt-copy",
            OperationKind::Move => "gt-move",
            OperationKind::Delete => "gt-delete",
            OperationKind::RootCopy => "gt-root-copy",
            OperationKind::RootMove => "gt-root-move",
            OperationKind::RootDelete => "gt-root-delete",
            OperationKind::ArchiveCompress | OperationKind::ArchiveExtract => "gt-7zip",
        };
        let started_at = Timestamp::now();
        if !self.background(name, move |tx| run(id, tx, profile)) {
            return None;
        }
        self.state.operations.push(OperationTask {
            id,
            kind,
            summary,
            profile,
            cancel,
            started_at,
            finished_at: None,
            progress: None,
            simple_percent: None,
            status_text: String::new(),
            is_running: true,
            error_count: 0,
            error_samples: Vec::new(),
            destination,
        });
        // Histórico de operações limitado (as em execução nunca são descartadas).
        let finished = self
            .state
            .operations
            .iter()
            .filter(|t| !t.is_running)
            .count();
        if finished > 50 {
            let mut drop_n = finished - 50;
            self.state.operations.retain(|t| {
                if !t.is_running && drop_n > 0 {
                    drop_n -= 1;
                    false
                } else {
                    true
                }
            });
        }
        Some((id, profile))
    }

    pub fn start_copy(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_operation(paths, FileAction::Copy(destination, mode))
    }

    pub fn start_move(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_operation(paths, FileAction::Move(destination, mode))
    }

    pub fn start_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_operation(paths, FileAction::Delete)
    }

    fn start_operation(&mut self, paths: Vec<PathBuf>, action: FileAction) -> Option<u64> {
        let first = paths.first()?;
        let count = format_integer(paths.len() as u64);
        let (kind, summary) = match &action {
            FileAction::Copy(dest, _) => (
                OperationKind::Copy,
                tf!(
                    "Copiar {count} item(ns) → {}",
                    "Copy {count} item(s) → {}",
                    folder_display_name(dest)
                ),
            ),
            FileAction::Move(dest, _) => (
                OperationKind::Move,
                tf!(
                    "Mover {count} item(ns) → {}",
                    "Move {count} item(s) → {}",
                    folder_display_name(dest)
                ),
            ),
            FileAction::Delete => (
                OperationKind::Delete,
                if paths.len() == 1 {
                    tf!("Excluir {}", "Delete {}", folder_display_name(first))
                } else {
                    tf!("Excluir {count} itens", "Delete {count} items")
                },
            ),
        };
        let continuous_write = self.state.settings.continuous_write;
        let cancel = CancelToken::new();
        let (id, profile) = self.push_task(
            kind,
            summary,
            Some(cancel.clone()),
            action.destination(),
            move |id, tx, profile| {
                let service = FileOperationService {
                    profile,
                    continuous_write,
                };
                let progress = Some(move |progress| {
                    let _ = tx.send(UiEvent::OperationProgress {
                        version: id,
                        progress,
                    });
                });
                let result = match action {
                    FileAction::Copy(dest, mode) => {
                        service.copy_to(&paths, &dest, cancel, mode, progress)
                    }
                    FileAction::Move(dest, mode) => {
                        service.move_to(&paths, &dest, cancel, mode, progress)
                    }
                    FileAction::Delete => FileOperationService::delete(
                        &paths,
                        profile.scanners,
                        profile.workers,
                        cancel,
                        profile.refresh_interval_seconds,
                        progress,
                    ),
                };
                UiEvent::OperationFinished {
                    version: id,
                    result,
                }
            },
        )?;
        self.state.status = match kind {
            OperationKind::Move => tf!("Movendo {count} item(ns)…", "Moving {count} item(s)…"),
            OperationKind::Delete => tf!(
                "Excluindo {count} item(ns) ({} scanners / {} workers)…",
                "Deleting {count} item(s) ({} scanners / {} workers)…",
                profile.scanners,
                profile.workers
            ),
            _ => tf!(
                "Copiando {count} item(ns) ({} scanners / {} workers)…",
                "Copying {count} item(s) ({} scanners / {} workers)…",
                profile.scanners,
                profile.workers
            ),
        };
        Some(id)
    }

    pub fn start_root_copy(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_elevated(paths, FileAction::Copy(destination, mode))
    }

    pub fn start_root_move(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        mode: CopyConflictMode,
    ) -> Option<u64> {
        self.start_elevated(paths, FileAction::Move(destination, mode))
    }

    pub fn start_root_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        self.start_elevated(paths, FileAction::Delete)
    }

    fn start_elevated(&mut self, paths: Vec<PathBuf>, action: FileAction) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let count = paths.len();
        let elev = crate::platform::elevation::elevation_label();
        let (kind, summary, waiting) = match &action {
            FileAction::Copy(dest, _) => (
                OperationKind::RootCopy,
                tf!(
                    "Copiar como {elev}: {count} item(ns) → {}",
                    "Copy as {elev}: {count} item(s) → {}",
                    folder_display_name(dest)
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para copiar…",
                    "Waiting for authentication ({elev}) to copy…"
                ),
            ),
            FileAction::Move(dest, _) => (
                OperationKind::RootMove,
                tf!(
                    "Mover como {elev}: {count} item(ns) → {}",
                    "Move as {elev}: {count} item(s) → {}",
                    folder_display_name(dest)
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para mover…",
                    "Waiting for authentication ({elev}) to move…"
                ),
            ),
            FileAction::Delete => (
                OperationKind::RootDelete,
                tf!(
                    "Excluir como {elev}: {count} item(ns)",
                    "Delete as {elev}: {count} item(s)"
                ),
                tf!(
                    "Aguardando autenticação ({elev}) para excluir…",
                    "Waiting for authentication ({elev}) to delete…"
                ),
            ),
        };
        self.state.status = waiting;
        self.push_task(
            kind,
            summary,
            None,
            action.destination(),
            move |id, _, _| {
                let result = match &action {
                    FileAction::Copy(dest, mode) => run_root_copy(&paths, dest, *mode),
                    FileAction::Move(dest, mode) => run_root_move(&paths, dest, *mode),
                    FileAction::Delete => run_root_delete(&paths),
                };
                let status = match (action, result.is_ok()) {
                    (FileAction::Copy(..), true) => tf!(
                        "{count} item(ns) copiado(s) como {elev}.",
                        "{count} item(s) copied as {elev}."
                    ),
                    (FileAction::Move(..), true) => tf!(
                        "{count} item(ns) movido(s) como {elev}.",
                        "{count} item(s) moved as {elev}."
                    ),
                    (FileAction::Delete, true) => tf!(
                        "{count} item(ns) excluído(s) como {elev}.",
                        "{count} item(s) deleted as {elev}."
                    ),
                    (FileAction::Copy(..), false) => tf!(
                        "Cópia como {elev} não concluída.",
                        "Copy as {elev} not completed."
                    ),
                    (FileAction::Move(..), false) => tf!(
                        "Mover como {elev} não concluído.",
                        "Move as {elev} not completed."
                    ),
                    (FileAction::Delete, false) => tf!(
                        "Exclusão como {elev} não concluída.",
                        "Delete as {elev} not completed."
                    ),
                };
                UiEvent::RootOperationFinished {
                    id,
                    status,
                    refresh: result.is_ok(),
                    dialog_error: result.err(),
                }
            },
        )
        .map(|(id, _)| id)
    }

    pub fn cancel_operation(&mut self, id: u64) {
        self.state.cancel_operation(id);
        self.state.status = t!(
            "Cancelando operação e limpando temporários…",
            "Canceling the operation and cleaning up temporary files…"
        )
        .to_string();
    }

    pub fn start_archive(
        &mut self,
        action: ArchiveAction,
        paths: Vec<PathBuf>,
        options: CompressionOptions,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let (label, kind) = match action {
            ArchiveAction::Compress => (t!("Compactando com 7-Zip", "Compressing with 7-Zip"), OperationKind::ArchiveCompress),
            ArchiveAction::ExtractHere => (t!("Extraindo aqui com 7-Zip", "Extracting here with 7-Zip"), OperationKind::ArchiveExtract),
            ArchiveAction::ExtractToFolder => {
                (t!("Extraindo para pasta com 7-Zip", "Extracting to folder with 7-Zip"), OperationKind::ArchiveExtract)
            }
        };
        let cancel = CancelToken::new();
        let summary = if paths.len() == 1 {
            format!("{label}: {}", folder_display_name(&paths[0]))
        } else {
            tf!("{label}: {} itens", "{label}: {} items", paths.len())
        };
        self.state.status = format!("{label}…");
        self.push_task(
            kind,
            summary,
            Some(cancel.clone()),
            None,
            move |id, tx, _| {
                let job_res = match action {
                    ArchiveAction::Compress => {
                        SevenZipIntegration::prepare_compression(&paths, None, &options)
                    }
                    ArchiveAction::ExtractHere | ArchiveAction::ExtractToFolder => {
                        SevenZipIntegration::prepare_extraction(
                            &paths[0],
                            action == ArchiveAction::ExtractToFolder,
                            None,
                            options.password.as_deref(),
                        )
                    }
                };
                match job_res {
                    Err(err) => UiEvent::ArchiveFinished {
                        id,
                        status: tf!("Erro 7-Zip: {err}", "7-Zip error: {err}"),
                        dialog_error: Some(err.to_string()),
                    },
                    Ok(job) => {
                        match job.run(
                            &cancel,
                            Some(move |pct| {
                                let _ = tx.send(UiEvent::ArchiveProgress {
                                    id,
                                    percent: pct,
                                    label: format!("{label} ({pct}%)"),
                                });
                            }),
                        ) {
                            Ok(0) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!("7-Zip concluído: {}", "7-Zip finished: {}", job.destination.display()),
                                dialog_error: None,
                            },
                            Ok(255) => UiEvent::ArchiveFinished {
                                id,
                                status: t!("Operação 7-Zip cancelada.", "7-Zip operation canceled.").to_string(),
                                dialog_error: None,
                            },
                            Ok(code) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!("7-Zip terminou com código {code}.", "7-Zip exited with code {code}."),
                                dialog_error: Some(tf!(
                                    "O 7-Zip retornou o código de erro {code}.", "7-Zip returned error code {code}."
                                )),
                            },
                            Err(err) => UiEvent::ArchiveFinished {
                                id,
                                status: tf!("Erro ao executar 7-Zip: {err}", "Error running 7-Zip: {err}"),
                                dialog_error: Some(err.to_string()),
                            },
                        }
                    }
                }
            },
        )
        .map(|(id, _)| id)
    }

    pub fn mount_volume(&mut self, device_path: PathBuf, label: String) {
        self.state.status = tf!("Montando {label}…", "Mounting {label}…");
        self.start_mount("gt-mount", label, move || {
            storage::mount_block_device(&device_path)
        });
    }

    pub fn unlock_and_mount_luks(
        &mut self,
        device_path: PathBuf,
        label: String,
        passphrase: String,
    ) {
        self.state.status = tf!("Desbloqueando {label}…", "Unlocking {label}…");
        self.start_mount("gt-luks", label, move || {
            storage::unlock_and_mount_luks(&device_path, &passphrase)
        });
    }

    fn start_mount(
        &mut self,
        name: &str,
        label: String,
        mount: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    ) {
        self.background(name, move |_| match mount() {
            Ok(mount_point) => UiEvent::VolumeMounted { label, mount_point },
            Err(message) => UiEvent::VolumeMountFailed { label, message },
        });
    }

    pub fn unmount_or_eject_volume(
        &mut self,
        device_path: PathBuf,
        parent_disk: Option<PathBuf>,
        label: String,
        eject: bool,
    ) {
        self.state.status = if eject {
            tf!("Ejetando {label}…", "Ejecting {label}…")
        } else {
            tf!("Desmontando {label}…", "Unmounting {label}…")
        };
        self.background("gt-unmount", move |_| {
            let res = if eject {
                storage::eject_block_device(&device_path, parent_disk.as_deref())
            } else {
                storage::unmount_block_device(&device_path)
            };
            match res {
                Ok(()) => UiEvent::VolumeUnmounted {
                    label,
                    ejected: eject,
                },
                Err(message) => UiEvent::VolumeUnmountFailed { label, message },
            }
        });
    }

    pub fn connect_network(&mut self, req: NetworkConnectRequest) {
        let label = req.display_label();
        self.state.status = tf!("Conectando em {label}…", "Connecting to {label}…");
        self.background(
            "gt-net-connect",
            move |_| match network::connect_network_share(&req) {
                Ok(mount_point) => UiEvent::NetworkConnected { label, mount_point },
                Err(message) => UiEvent::NetworkConnectFailed { label, message },
            },
        );
    }

    pub fn disconnect_network(&mut self, share: MountedNetworkShare) {
        let label = share.display_name.clone();
        self.state.status = tf!("Desconectando {label}…", "Disconnecting {label}…");
        self.background(
            "gt-net-disconnect",
            move |_| match network::disconnect_network_share(&share) {
                Ok(()) => UiEvent::NetworkDisconnected { label },
                Err(message) => UiEvent::NetworkDisconnectFailed { label, message },
            },
        );
    }

    pub fn export_directory_tree_async(&mut self, target_dir: PathBuf, output_file: PathBuf) {
        self.state.status = t!(
            "Exportando lista de pastas e subpastas…",
            "Exporting the list of folders and subfolders…"
        )
        .to_string();
        let show_hidden = self.state.show_hidden;
        self.background("gt-export-tree", move |_| {
            match export_directory_tree(&target_dir, &output_file, show_hidden) {
                Ok(stats) => UiEvent::DirectoryTreeExported {
                    status: tf!(
                        "Lista exportada: {} pastas · {} arquivos em {}",
                        "List exported: {} folders · {} files to {}",
                        format_integer(stats.folders),
                        format_integer(stats.files),
                        output_file.display()
                    ),
                    dialog_error: None,
                },
                Err(err) => UiEvent::DirectoryTreeExported {
                    status: t!(
                        "Falha ao exportar lista de pastas.",
                        "Failed to export the folder list."
                    )
                    .to_string(),
                    dialog_error: Some(err.to_string()),
                },
            }
        });
    }

    /// Drains all pending worker events, updating `self.state` and returning aggregated UI hints.
    pub fn poll_events(&mut self) -> (usize, EventOutcome) {
        let mut count = 0usize;
        let mut outcome = EventOutcome::default();
        while let Ok(ev) = self.rx.try_recv() {
            count += 1;
            self.apply_event(ev, &mut outcome);
        }
        if !outcome.operations_finished.is_empty()
            && self.state.close_after_cancel
            && !self.state.has_running_operations()
        {
            outcome.should_close_window = true;
            outcome.reload_directory = false;
        }
        (count, outcome)
    }

    fn finish_operation(
        &mut self,
        id: u64,
        out: &mut EventOutcome,
        refresh: bool,
    ) -> Option<&mut OperationTask> {
        out.operations_finished.push(id);
        out.reload_directory |= refresh;
        let task = self.state.operation_mut(id)?;
        task.is_running = false;
        task.cancel = None;
        task.finished_at = Some(Timestamp::now());
        Some(task)
    }

    fn finish_external(
        &mut self,
        id: u64,
        status: String,
        error: Option<(String, String)>,
        refresh: bool,
        out: &mut EventOutcome,
    ) {
        if let Some(task) = self.finish_operation(id, out, refresh) {
            task.status_text.clone_from(&status);
            if let Some((_, message)) = &error {
                task.error_count = 1;
                task.error_samples.push(message.clone());
            } else if matches!(
                task.kind,
                OperationKind::ArchiveCompress | OperationKind::ArchiveExtract
            ) {
                task.simple_percent = Some(100);
            }
        }
        if error.is_some() {
            out.dialog_error = error;
        }
        self.state.status = status;
    }

    fn finish_load_timing(&mut self) {
        self.state.last_load_elapsed = self.state.load_started.take().map(|t| t.elapsed());
    }

    fn apply_event(&mut self, ev: UiEvent, out: &mut EventOutcome) {
        match ev {
            UiEvent::DirectoryPreview { version, items } => {
                if self.state.load_version == version && self.state.is_loading {
                    self.state.all_items = items;
                    self.state.recompute_visible();
                }
            }
            UiEvent::DirectoryLoaded {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                watch,
                version,
                prepared,
                items,
                status,
            } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.pending_nav = None;
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    self.watch = watch;
                }
                self.state.all_items = items;
                let (visible, order, filter) = prepared;
                self.state.apply_visible(visible, order, Some(&filter));
                self.finish_load_timing();
                self.state.status = status;
                out.directory_loaded = true;
            }
            UiEvent::DirectoryLoadFailed { version, message } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.finish_load_timing();
                self.state.all_items.clear();
                self.state.visible.clear();
                self.state.update_counts();
                self.state.status = message.clone();
                out.directory_loaded = true;
                out.load_failed = Some(message);
            }
            UiEvent::AdvancedSearchProgress {
                version,
                progress,
                literal,
            } => {
                if version != self.state.load_version || !self.state.is_searching {
                    return;
                }
                let lines_part = if literal || progress.matching_lines > 0 {
                    tf!(" · {} linhas", " · {} lines", format_integer(progress.matching_lines))
                } else {
                    String::new()
                };
                self.state.status = tf!(
                    "Pesquisando… {} examinados · {} encontrados{lines_part} · {}",
                    "Searching… {} examined · {} found{lines_part} · {}",
                    format_integer(progress.examined_files),
                    format_integer(progress.found_files as u64),
                    format_elapsed_precise(progress.elapsed)
                );
                self.state.search_progress = Some(progress);
            }
            UiEvent::AdvancedSearchFinished {
                result_rows,
                version,
                result,
                items,
                visible,
                order,
                literal,
            } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.finish_load_timing();
                let lines_part = if literal || result.matching_lines > 0 {
                    tf!(" · {} linhas", " · {} lines", format_integer(result.matching_lines))
                } else {
                    String::new()
                };
                let headline = if result.truncated {
                    t!(
                        "Limite de resultados atingido (parcial)",
                        "Result limit reached (partial)"
                    )
                } else if result.cancelled {
                    t!("Busca cancelada (parcial)", "Search canceled (partial)")
                } else {
                    t!("Busca concluída", "Search completed")
                };
                self.state.status = tf!(
                    "{headline}: {} encontrados em {} examinados{lines_part} · Tempo: {}",
                    "{headline}: {} found in {} examined{lines_part} · Time: {}",
                    format_integer(items.len() as u64),
                    format_integer(result.examined_files),
                    format_elapsed_precise(result.elapsed)
                );
                self.state.all_items = items;
                if result.errors > 0 {
                    self.state
                        .status
                        .push_str(&tf!(" · {} erros", " · {} errors", result.errors));
                }
                self.state.result_rows = result_rows;
                self.state.last_search_result = Some(result);
                self.state.apply_visible(visible, order, None);
                out.search_finished = true;
                out.directory_loaded = true;
            }
            UiEvent::OperationProgress { version, progress } => {
                if let Some(task) = self.state.operation_mut(version) {
                    task.progress = Some(progress);
                }
            }
            UiEvent::OperationFinished { version, result } => {
                if let Some(task) = self.finish_operation(version, out, true) {
                    task.error_count =
                        result.final_progress.errors.max(result.errors.len() as u64) as usize;
                    task.error_samples = result.errors.into_iter().take(200).collect();
                    task.status_text = match result.final_progress.phase {
                        OperationPhase::Cancelled => t!("Cancelada", "Canceled").to_string(),
                        _ if task.error_count > 0 => {
                            tf!(
                                "Concluída com {} erro(s)",
                                "Completed with {} error(s)",
                                format_integer(task.error_count as u64)
                            )
                        }
                        _ => t!("Concluída", "Completed").to_string(),
                    };
                    let status = match result.final_progress.phase {
                        OperationPhase::Cancelled => {
                            t!("Operação cancelada.", "Operation canceled.").to_string()
                        }
                        _ if task.error_count > 0 => tf!(
                            "Concluído com {} erro(s) ({} arquivos).",
                            "Completed with {} error(s) ({} files).",
                            format_integer(task.error_count as u64),
                            format_integer(result.final_progress.completed_files)
                        ),
                        _ => tf!(
                            "Operação concluída: {} arquivos · {} em {}.",
                            "Operation completed: {} files · {} in {}.",
                            format_integer(result.final_progress.completed_files),
                            crate::core::models::format_size(result.final_progress.completed_bytes),
                            format_elapsed_precise(result.final_progress.elapsed)
                        ),
                    };
                    task.progress = Some(result.final_progress);
                    self.state.status = status;
                }
            }
            UiEvent::ArchiveProgress { id, percent, label } => {
                if let Some(task) = self.state.operation_mut(id) {
                    task.simple_percent = Some(percent);
                    task.status_text = label.clone();
                }
                self.state.status = label;
            }
            UiEvent::ArchiveFinished {
                id,
                status,
                dialog_error,
            } => {
                let error = dialog_error.map(|err| ("7-Zip".to_owned(), err));
                let refresh = error.is_none();
                self.finish_external(id, status, error, refresh, out);
            }
            UiEvent::TreeChildrenLoaded {
                node_id,
                children,
                error,
            } => {
                out.tree_children_loaded.push((node_id, children, error));
            }
            UiEvent::VolumeMounted { label, mount_point } => {
                self.state.status = tf!("{label} montado em {}", "{label} mounted at {}", mount_point.display());
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
                out.navigate_to = Some(mount_point);
            }
            UiEvent::VolumeMountFailed { label, message } => {
                self.state.status = tf!("Não foi possível montar {label}.", "Could not mount {label}.");
                out.dialog_error = Some((tf!("Montar {label}", "Mount {label}"), message));
            }
            UiEvent::VolumeUnmounted { label, ejected } => {
                self.state.status = if ejected {
                    tf!("{label} ejetado com segurança.", "{label} safely ejected.")
                } else {
                    tf!("{label} desmontado.", "{label} unmounted.")
                };
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
            }
            UiEvent::VolumeUnmountFailed { label, message } => {
                self.state.status = tf!("Falha ao desconectar {label}.", "Failed to disconnect {label}.");
                out.dialog_error = Some((tf!("Unidade {label}", "Drive {label}"), message));
            }
            UiEvent::NetworkConnected { label, mount_point } => {
                self.state.status = tf!("Conectado a {label}", "Connected to {label}");
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
                out.navigate_to = Some(mount_point);
            }
            UiEvent::NetworkConnectFailed { label, message } => {
                self.state.status = tf!("Falha ao conectar em {label}.", "Failed to connect to {label}.");
                out.dialog_error = Some((tf!("Conectar em {label}", "Connect to {label}"), message));
            }
            UiEvent::NetworkDisconnected { label } => {
                self.state.status = tf!("{label} desconectado.", "{label} disconnected.");
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
            }
            UiEvent::NetworkDisconnectFailed { label, message } => {
                self.state.status = tf!("Falha ao desconectar {label}.", "Failed to disconnect {label}.");
                out.dialog_error = Some((tf!("Desconectar {label}", "Disconnect {label}"), message));
            }
            UiEvent::DirectoryTreeExported {
                status,
                dialog_error,
            } => {
                self.state.status = status;
                if let Some(err) = dialog_error {
                    out.dialog_error = Some((t!("Exportar lista de pastas", "Export folder list").to_string(), err));
                }
            }
            UiEvent::RootOperationFinished {
                id,
                status,
                dialog_error,
                refresh,
            } => {
                let error = dialog_error.map(|err| {
                    (
                        tf!(
                            "Operação como {}",
                            "Operation as {}",
                            crate::platform::elevation::elevation_label()
                        ),
                        err,
                    )
                });
                self.finish_external(id, status, error, refresh, out);
            }
        }
    }
}
