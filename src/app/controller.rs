use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::app::file_operations::{
    run_root_copy, run_root_delete, run_root_move, safe_rename, CopyConflictMode, FileOperationService,
};
use crate::app::search_service::{export_directory_tree, FileSearchService};
use crate::app::state::{AppState, OperationKind, OperationTask, TreeNodeData, UiEvent};
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{
    compare_ci, folder_display_name, format_elapsed_precise, format_integer, sort_places_ci, ExplorerItem, Place,
    SortColumn,
};
use crate::core::network_models::{parse_network_uri, MountedNetworkShare, NetworkBookmark, NetworkConnectRequest};
use crate::core::operation_progress::{CancelToken, OperationPhase};
use crate::core::parallel::{par_walk, recommended_io_threads, WalkDecision};
use crate::core::paths::{expand_address, normalize_lexical};
use crate::core::search_query::{CompiledSearchQuery, ContentSearchMode, SearchRequest};
use jiff::Timestamp;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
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
    pub fn send(&self, ev: UiEvent) -> Result<(), mpsc::SendError<UiEvent>> {
        let res = self.tx.send(ev);
        if let Ok(guard) = self.notifier.read()
            && let Some(n) = guard.as_ref()
        {
            n();
        }
        res
    }
}

/// UI-agnostic application controller.
/// Drives navigation, directory loading, search, copy/delete/root operations,
/// 7-Zip archives, storage volumes, and network shares for any UI frontend.
pub struct ExplorerController {
    pub state: AppState,
    tx: EventSender,
    rx: mpsc::Receiver<UiEvent>,
    cache: super::dir_cache::Cache,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    watch: Option<super::dir_cache::Watch>,
    pending_nav: Option<(u64, PathBuf, Vec<PathBuf>, Vec<PathBuf>)>,
}

impl Default for ExplorerController {
    fn default() -> Self {
        Self::new()
    }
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
        let (tx, rx) = mpsc::channel();
        let tx = EventSender {
            tx,
            notifier: Arc::new(RwLock::new(None)),
        };
        let mut state = AppState::new();
        // Discos e compartilhamentos de rede são lidos em paralelo com a primeira listagem.
        let (vols, sig, shares) = thread::scope(|s| {
            let v = s.spawn(crate::platform::storage::list_storage_volumes);
            let n = s.spawn(crate::platform::network::list_mounted_network_shares);
            let sig = crate::platform::storage::storage_state_signature();
            (v.join().unwrap_or_default(), sig, n.join().unwrap_or_default())
        });
        state.storage_volumes = vols;
        state.last_storage_signature = sig;
        state.mounted_network_shares = shares;
        let mut ctrl = Self {
            state,
            tx,
            rx,
            pending_nav: None,
            cache: Default::default(),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            watch: None,
        };
        let initial = ctrl.state.current_path.clone();
        ctrl.load_directory(initial);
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
        let sig = crate::platform::storage::storage_state_signature();
        if sig != self.state.last_storage_signature {
            self.state.last_storage_signature = sig;
            self.refresh_sidebar_data();
            return true;
        }
        false
    }

    pub fn refresh_sidebar_data(&mut self) {
        self.state.storage_volumes = crate::platform::storage::list_storage_volumes();
        self.state.last_storage_signature = crate::platform::storage::storage_state_signature();
        self.state.mounted_network_shares = crate::platform::network::list_mounted_network_shares();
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
            self.cache
                .remember(&self.state.current_path, self.state.show_hidden, &self.state.all_items);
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
            let old = self.history();
            self.state.forward_stack.push(self.state.current_path.clone());
            self.navigate(prev, false);
            self.pending_nav = Some(old);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.state.forward_stack.pop() {
            let old = self.history();
            self.state.back_stack.push(self.state.current_path.clone());
            self.navigate(next, false);
            self.pending_nav = Some(old);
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
        self.state.search_text = text.clone();
        self.state.simple_matcher = FileSearchMatcher::compile(Some(&text), false);
        if self.state.active_search_request.is_some() || self.state.settings.search_subfolders {
            self.reload();
        } else {
            self.state.recompute_visible();
            self.state.status = if text.trim().is_empty() {
                tf!(
                    "{} pastas · {} arquivos", "{} folders · {} files",
                    format_integer(self.state.dir_count as u64),
                    format_integer(self.state.file_count as u64)
                )
            } else {
                tf!(
                    "{} item(ns) encontrado(s) para \"{}\"", "{} item(s) found for \"{}\"",
                    format_integer(self.state.visible.len() as u64),
                    text.trim()
                )
            };
        }
    }

    pub fn start_advanced_search(&mut self, mut req: SearchRequest) -> Result<(), String> {
        req.search_subfolders = self.state.settings.search_subfolders || req.search_subfolders;
        req.show_hidden = self.state.show_hidden || req.show_hidden;
        if let Err(err) = CompiledSearchQuery::compile(&req) {
            return Err(err.to_string());
        }
        self.state.search_text = req.name_query.clone();
        self.state.simple_matcher = FileSearchMatcher::compile(Some(&req.name_query), false);
        self.state.active_search_request = Some(req);
        self.state.last_search_result = None;
        self.reload();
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
        self.state.recompute_visible();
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
    /// simples por nome nas subpastas usa a varredura paralela [`par_walk`].
    pub fn load_directory(&mut self, path: PathBuf) {
        self.pending_nav = None;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.watch = None;
        }
        let active_req = if let Some(mut req) = self.state.active_search_request.clone() {
            req.name_query = self.state.search_text.clone();
            req.search_subfolders = self.state.settings.search_subfolders || req.search_subfolders;
            req.show_hidden = self.state.show_hidden || req.show_hidden;
            if let Err(err) = CompiledSearchQuery::compile(&req) {
                if let Some(c) = self.state.nav_cancel.take() {
                    c.cancel();
                }
                self.state.load_version += 1;
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.state.status = tf!("Pesquisa por nome inválida: {err}", "Invalid name search: {err}");
                return;
            }
            self.state.active_search_request = Some(req.clone());
            Some(req)
        } else {
            None
        };

        if let Some(c) = self.state.nav_cancel.take() {
            c.cancel();
        }
        self.state.load_version += 1;
        let version = self.state.load_version;
        let cancel = CancelToken::new();
        self.state.nav_cancel = Some(cancel.clone());
        self.state.is_loading = true;
        self.state.is_searching = active_req.is_some();
        self.state.search_progress = None;
        self.state.load_started = Some(Instant::now());
        self.state.result_rows = Default::default();
        self.state.all_items = Vec::new();
        self.state.visible = Vec::new();
        self.state.dir_count = 0;
        self.state.file_count = 0;
        self.state.visible_bytes = 0;

        let show_hidden = self.state.show_hidden;
        let search_subfolders = self.state.settings.search_subfolders;
        let search_text = self.state.search_text.clone();

        let order = (self.state.sort_column, self.state.sort_ascending);
        if let Some(req) = active_req {
            self.state.status = t!(
                "Pesquisando arquivos com os filtros selecionados…",
                "Searching files with the selected filters…"
            )
            .to_string();
            let tx = self.tx.clone();
            let literal = req.contents_mode == ContentSearchMode::Literal && !req.contents_query.trim().is_empty();
            let spawn = thread::Builder::new().name("gt-adv-search".to_string()).spawn(move || {
                let tx_prog = tx.clone();
                let res = FileSearchService::search(
                    &path,
                    &req,
                    cancel,
                    Some(move |p| {
                        let _ = tx_prog.send(UiEvent::AdvancedSearchProgress {
                            version,
                            progress: p,
                            literal,
                        });
                    }),
                );
                match res {
                    Ok(mut result) => {
                        let files = std::mem::take(&mut result.files);
                        let items: Vec<ExplorerItem> = files
                            .into_iter()
                            .map(|m| {
                                let extension = m
                                    .full_path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("")
                                    .to_ascii_uppercase();
                                ExplorerItem {
                                    full_path: m.full_path,
                                    name: m.name,
                                    is_directory: false,
                                    is_symlink: false,
                                    created: m.created,
                                    modified: m.modified,
                                    accessed: None,
                                    extension,
                                    size: m.length,
                                    content_matches: m.content_matches,
                                }
                            })
                            .collect();
                        let mut visible: Vec<_> = (0..items.len()).collect();
                        crate::models::sort_indices(&items, &mut visible, order.0, order.1);
                        let result_rows = crate::search_results::ResultRows::build(&items, &visible);
                        let _ = tx.send(UiEvent::AdvancedSearchFinished {
                            result_rows,
                            items,
                            visible,
                            order,
                            version,
                            result,
                            literal,
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(UiEvent::DirectoryLoadFailed {
                            version,
                            message: err.to_string(),
                        });
                    }
                }
            });
            if let Err(e) = spawn {
                let _ = self.tx.send(UiEvent::DirectoryLoadFailed {
                    version,
                    message: e.to_string(),
                });
            }
            return;
        }

        let recursive = search_subfolders && !search_text.trim().is_empty();
        self.state.status = if recursive {
            t!(
                "Pesquisando arquivos e pastas nas subpastas…",
                "Searching files and folders in subfolders…"
            )
            .to_string()
        } else {
            t!("Carregando pasta…", "Loading folder…").to_string()
        };

        let tx = self.tx.clone();
        let matcher = FileSearchMatcher::compile(Some(&search_text), false);
        let recursive_matcher = matcher.clone();
        let filter = search_text.clone();
        let prepare = move |items: &[ExplorerItem]| {
            let mut visible: Vec<_> = (0..items.len())
                .filter(|&i| recursive || matcher.matches(&items[i].name))
                .collect();
            crate::core::models::sort_indices(items, &mut visible, order.0, order.1);
            (visible, order, filter)
        };
        let spawn = thread::Builder::new().name("gt-dir-load".to_string()).spawn(move || {
            if recursive {
                let failures = std::sync::atomic::AtomicUsize::new(0);
                let result = Mutex::new(Vec::<ExplorerItem>::new());
                let truncated = AtomicBool::new(false);
                const MAX_ITEMS: usize = crate::app::search_service::MAX_SEARCH_RESULTS;
                par_walk(
                    &path,
                    recommended_io_threads(),
                    true,
                    &cancel,
                    |we| {
                        let name_os = we.entry.file_name();
                        let name = name_os.to_string_lossy();
                        if !show_hidden && name.starts_with('.') {
                            return WalkDecision::Skip;
                        }
                        let decision = if we.file_type.is_dir() && !we.file_type.is_symlink() {
                            WalkDecision::Descend
                        } else {
                            WalkDecision::Skip
                        };
                        let matches = recursive_matcher.matches(&name);
                        // No macOS, o Finder pode ocultar uma pasta sem ponto no nome.
                        // Confira a pasta antes de descer, mesmo se só os filhos casarem.
                        let check_folder = cfg!(target_os = "macos") && !show_hidden && we.file_type.is_dir();
                        if matches || check_folder {
                            let Ok(meta) = we.entry.metadata() else {
                                failures.fetch_add(1, Ordering::Relaxed);
                                return if check_folder { WalkDecision::Skip } else { decision };
                            };
                            #[cfg(target_os = "macos")]
                            if !show_hidden && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta)) {
                                return WalkDecision::Skip;
                            }
                            if !matches {
                                return decision;
                            }
                            let item = ExplorerItem::from_metadata(we.path(), name.into_owned(), &meta);
                            let mut g = result.lock().unwrap();
                            if g.len() < MAX_ITEMS {
                                g.push(item);
                            } else {
                                truncated.store(true, Ordering::Relaxed);
                                cancel.cancel();
                            }
                        }
                        decision
                    },
                    |_, _| {
                        failures.fetch_add(1, Ordering::Relaxed);
                    },
                );
                let failures = failures.into_inner();
                let was_truncated = truncated.load(Ordering::Relaxed);
                if cancel.is_cancelled() && !was_truncated {
                    return;
                }
                let items = result.into_inner().unwrap_or_default();
                let count = items.len();
                let _ = tx.send(UiEvent::DirectoryLoaded {
                    version,
                    #[cfg(any(target_os = "linux", target_os = "macos"))]
                    watch: None,
                    prepared: prepare(&items),
                    items,
                    status: if was_truncated {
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
                    },
                });
            } else {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                let watch = super::dir_cache::Watch::start(&path);
                match read_directory(&path, show_hidden, &cancel, |chunk| {
                    let _ = tx.send(UiEvent::DirectoryPreview { version, items: chunk });
                }) {
                    Ok((result, skipped)) => {
                        if cancel.is_cancelled() {
                            return;
                        }
                        let dirs = result.iter().filter(|i| i.is_directory).count();
                        let files = result.len() - dirs;
                        let _ = tx.send(UiEvent::DirectoryLoaded {
                            version,
                            #[cfg(any(target_os = "linux", target_os = "macos"))]
                            watch,
                            prepared: prepare(&result),
                            items: result,
                            status: tf!(
                                "{} pastas · {} arquivos",
                                "{} folders · {} files",
                                format_integer(dirs as u64),
                                format_integer(files as u64)
                            ) + &if skipped == 0 {
                                String::new()
                            } else {
                                tf!(" · {skipped} falhas de leitura", " · {skipped} read failures")
                            },
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(UiEvent::DirectoryLoadFailed {
                            version,
                            message: tf!(
                                "Não foi possível ler a pasta: {err}",
                                "Could not read the folder: {err}"
                            ),
                        });
                    }
                }
            }
        });
        if let Err(e) = spawn {
            let _ = self.tx.send(UiEvent::DirectoryLoadFailed {
                version,
                message: e.to_string(),
            });
        }
    }

    pub fn load_tree_children(&self, node_id: u64, path: PathBuf) {
        let tx = self.tx.clone();
        let show_hidden = self.state.show_hidden;
        let _ = thread::Builder::new()
            .name("gt-tree-load".to_string())
            .spawn(move || match fs::read_dir(&path) {
                Ok(rd) => {
                    let mut dirs = Vec::new();
                    for entry in rd.flatten() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if !show_hidden && crate::platform::fs_ops::is_hidden_dir_entry(&entry) {
                            continue;
                        }
                        if let Ok(ft) = entry.file_type()
                            && ft.is_dir()
                            && !ft.is_symlink()
                        {
                            dirs.push((name, entry.path()));
                        }
                    }
                    dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));
                    let children = dirs
                        .into_iter()
                        .map(|(name, p)| TreeNodeData {
                            id: 0,
                            tooltip: p.to_string_lossy().into_owned(),
                            path: Some(p),
                            name,
                            icon_name: "folder-symbolic".to_string(),
                            loaded: false,
                            is_placeholder: false,
                            device_path: None,
                            parent_disk: None,
                            is_removable: false,
                            is_encrypted: false,
                            is_system_root: false,
                        })
                        .collect();
                    let _ = tx.send(UiEvent::TreeChildrenLoaded {
                        node_id,
                        children,
                        error: None,
                    });
                }
                Err(err) => {
                    let _ = tx.send(UiEvent::TreeChildrenLoaded {
                        node_id,
                        children: Vec::new(),
                        error: Some(err.to_string()),
                    });
                }
            });
    }

    fn push_task(
        &mut self,
        kind: OperationKind,
        summary: String,
        deleting: bool,
        cancel: Option<CancelToken>,
        destination: Option<PathBuf>,
    ) -> u64 {
        let id = self.state.alloc_operation_id();
        let profile = self.state.settings.get_operation_profile(deleting);
        self.state.operations.push(OperationTask {
            id,
            kind,
            summary,
            profile,
            cancel,
            started_at: Timestamp::now(),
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
        let finished = self.state.operations.iter().filter(|t| !t.is_running).count();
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
        id
    }

    /// Inicia uma cópia (várias podem rodar ao mesmo tempo, cada uma com seu perfil de threads).
    pub fn start_copy(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        conflict_mode: CopyConflictMode,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let profile = self.state.settings.get_operation_profile(false);
        let cancel = CancelToken::new();
        let summary = tf!(
            "Copiar {} item(ns) → {}", "Copy {} item(s) → {}",
            format_integer(paths.len() as u64),
            folder_display_name(&destination)
        );
        let id = self.push_task(
            OperationKind::Copy,
            summary,
            false,
            Some(cancel.clone()),
            Some(destination.clone()),
        );
        self.state.status = tf!(
            "Copiando {} item(ns) ({} scanners / {} workers)…", "Copying {} item(s) ({} scanners / {} workers)…",
            format_integer(paths.len() as u64),
            profile.scanners,
            profile.workers
        );

        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-copy".to_string())
            .spawn(move || {
                let tx_prog = tx.clone();
                let res = FileOperationService::copy(
                    &paths,
                    &destination,
                    profile.scanners,
                    profile.workers,
                    cancel,
                    profile.refresh_interval_seconds,
                    conflict_mode,
                    Some(move |p| {
                        let _ = tx_prog.send(UiEvent::OperationProgress {
                            version: id,
                            progress: p,
                        });
                    }),
                );
                let _ = tx.send(UiEvent::OperationFinished {
                    version: id,
                    result: res,
                });
            });
        Some(id)
    }

    /// Move itens (renomeação instantânea no mesmo disco; cópia segura + exclusão entre discos).
    pub fn start_move(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        conflict_mode: CopyConflictMode,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let profile = self.state.settings.get_operation_profile(false);
        let cancel = CancelToken::new();
        let summary = tf!(
            "Mover {} item(ns) → {}", "Move {} item(s) → {}",
            format_integer(paths.len() as u64),
            folder_display_name(&destination)
        );
        let id = self.push_task(
            OperationKind::Move,
            summary,
            false,
            Some(cancel.clone()),
            Some(destination.clone()),
        );
        self.state.status = tf!("Movendo {} item(ns)…", "Moving {} item(s)…", format_integer(paths.len() as u64));
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-move".to_string())
            .spawn(move || {
                let tx_prog = tx.clone();
                let res = FileOperationService::move_items(
                    &paths,
                    &destination,
                    profile.scanners,
                    profile.workers,
                    cancel,
                    profile.refresh_interval_seconds,
                    conflict_mode,
                    Some(move |p| {
                        let _ = tx_prog.send(UiEvent::OperationProgress {
                            version: id,
                            progress: p,
                        });
                    }),
                );
                let _ = tx.send(UiEvent::OperationFinished {
                    version: id,
                    result: res,
                });
            });
        Some(id)
    }

    pub fn start_root_move(
        &mut self,
        sources: Vec<PathBuf>,
        destination: PathBuf,
        conflict_mode: CopyConflictMode,
    ) -> Option<u64> {
        if sources.is_empty() {
            return None;
        }
        let elev = crate::platform::elevation::elevation_label();
        let id = self.push_task(
            OperationKind::RootMove,
            tf!(
                "Mover como {elev}: {} item(ns) → {}", "Move as {elev}: {} item(s) → {}",
                sources.len(),
                folder_display_name(&destination)
            ),
            false,
            None,
            Some(destination.clone()),
        );
        self.state.status = tf!("Aguardando autenticação ({elev}) para mover…", "Waiting for authentication ({elev}) to move…");
        let tx = self.tx.clone();
        let count = sources.len();
        let _ = thread::Builder::new()
            .name("gt-root-move".to_string())
            .spawn(move || {
                let ev = match run_root_move(&sources, &destination, conflict_mode) {
                    Ok(()) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("{count} item(ns) movido(s) como {elev}.", "{count} item(s) moved as {elev}."),
                        dialog_error: None,
                        refresh: true,
                    },
                    Err(err) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("Mover como {elev} não concluído.", "Move as {elev} not completed."),
                        dialog_error: Some(err),
                        refresh: false,
                    },
                };
                let _ = tx.send(ev);
            });
        Some(id)
    }

    pub fn start_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let profile = self.state.settings.get_operation_profile(true);
        let cancel = CancelToken::new();
        let summary = if paths.len() == 1 {
            tf!("Excluir {}", "Delete {}", folder_display_name(&paths[0]))
        } else {
            tf!("Excluir {} itens", "Delete {} items", format_integer(paths.len() as u64))
        };
        let id = self.push_task(OperationKind::Delete, summary, true, Some(cancel.clone()), None);
        self.state.status = tf!(
            "Excluindo {} item(ns) ({} scanners / {} workers)…", "Deleting {} item(s) ({} scanners / {} workers)…",
            format_integer(paths.len() as u64),
            profile.scanners,
            profile.workers
        );

        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-delete".to_string())
            .spawn(move || {
                let tx_prog = tx.clone();
                let res = FileOperationService::delete(
                    &paths,
                    profile.scanners,
                    profile.workers,
                    cancel,
                    profile.refresh_interval_seconds,
                    Some(move |p| {
                        let _ = tx_prog.send(UiEvent::OperationProgress {
                            version: id,
                            progress: p,
                        });
                    }),
                );
                let _ = tx.send(UiEvent::OperationFinished {
                    version: id,
                    result: res,
                });
            });
        Some(id)
    }

    pub fn start_root_copy(
        &mut self,
        sources: Vec<PathBuf>,
        destination: PathBuf,
        conflict_mode: CopyConflictMode,
    ) -> Option<u64> {
        if sources.is_empty() {
            return None;
        }
        let elev = crate::platform::elevation::elevation_label();
        let id = self.push_task(
            OperationKind::RootCopy,
            tf!(
                "Copiar como {elev}: {} item(ns) → {}", "Copy as {elev}: {} item(s) → {}",
                sources.len(),
                folder_display_name(&destination)
            ),
            false,
            None,
            Some(destination.clone()),
        );
        self.state.status = tf!("Aguardando autenticação ({elev}) para copiar…", "Waiting for authentication ({elev}) to copy…");
        let tx = self.tx.clone();
        let count = sources.len();
        let _ = thread::Builder::new()
            .name("gt-root-copy".to_string())
            .spawn(move || {
                let ev = match run_root_copy(&sources, &destination, conflict_mode) {
                    Ok(()) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("{count} item(ns) copiado(s) como {elev}.", "{count} item(s) copied as {elev}."),
                        dialog_error: None,
                        refresh: true,
                    },
                    Err(err) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("Cópia como {elev} não concluída.", "Copy as {elev} not completed."),
                        dialog_error: Some(err),
                        refresh: false,
                    },
                };
                let _ = tx.send(ev);
            });
        Some(id)
    }

    pub fn start_root_delete(&mut self, paths: Vec<PathBuf>) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let elev = crate::platform::elevation::elevation_label();
        let id = self.push_task(
            OperationKind::RootDelete,
            tf!("Excluir como {elev}: {} item(ns)", "Delete as {elev}: {} item(s)", paths.len()),
            true,
            None,
            None,
        );
        self.state.status = tf!("Aguardando autenticação ({elev}) para excluir…", "Waiting for authentication ({elev}) to delete…");
        let tx = self.tx.clone();
        let count = paths.len();
        let _ = thread::Builder::new()
            .name("gt-root-delete".to_string())
            .spawn(move || {
                let ev = match run_root_delete(&paths) {
                    Ok(()) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("{count} item(ns) excluído(s) como {elev}.", "{count} item(s) deleted as {elev}."),
                        dialog_error: None,
                        refresh: true,
                    },
                    Err(err) => UiEvent::RootOperationFinished {
                        id,
                        status: tf!("Exclusão como {elev} não concluída.", "Delete as {elev} not completed."),
                        dialog_error: Some(err),
                        refresh: false,
                    },
                };
                let _ = tx.send(ev);
            });
        Some(id)
    }

    pub fn cancel_operation(&mut self, id: u64) {
        self.state.cancel_operation(id);
        self.state.status = t!("Cancelando operação e limpando temporários…", "Canceling the operation and cleaning up temporary files…").to_string();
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
        let id = self.push_task(kind, summary, false, Some(cancel.clone()), None);
        self.state.status = format!("{label}…");

        let tx = self.tx.clone();
        let label_owned = label.to_string();
        let _ = thread::Builder::new()
            .name("gt-7zip".to_string())
            .spawn(move || {
                let job_res = match action {
                    ArchiveAction::Compress => {
                        SevenZipIntegration::prepare_compression(&paths, None, &options)
                    }
                    ArchiveAction::ExtractHere => SevenZipIntegration::prepare_extraction(
                        &paths[0],
                        false,
                        None,
                        options.password.as_deref(),
                    ),
                    ArchiveAction::ExtractToFolder => SevenZipIntegration::prepare_extraction(
                        &paths[0],
                        true,
                        None,
                        options.password.as_deref(),
                    ),
                };
                let ev = match job_res {
                    Err(err) => UiEvent::ArchiveFinished {
                        id,
                        status: tf!("Erro 7-Zip: {err}", "7-Zip error: {err}"),
                        dialog_error: Some(err.to_string()),
                    },
                    Ok(job) => {
                        let tx_p = tx.clone();
                        let lbl = label_owned.clone();
                        match job.run(
                            &cancel,
                            Some(move |pct| {
                                let _ = tx_p.send(UiEvent::ArchiveProgress {
                                    id,
                                    percent: pct,
                                    label: format!("{lbl} ({pct}%)"),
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
                };
                let _ = tx.send(ev);
            });
        Some(id)
    }

    pub fn mount_volume(&mut self, device_path: PathBuf, label: String) {
        self.state.status = tf!("Montando {label}…", "Mounting {label}…");
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-mount".to_string())
            .spawn(move || match crate::platform::storage::mount_block_device(&device_path) {
                Ok(mp) => {
                    let _ = tx.send(UiEvent::VolumeMounted {
                        label,
                        mount_point: mp,
                    });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::VolumeMountFailed { label, message });
                }
            });
    }

    pub fn unlock_and_mount_luks(&mut self, device_path: PathBuf, label: String, passphrase: String) {
        self.state.status = tf!("Desbloqueando {label}…", "Unlocking {label}…");
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-luks".to_string())
            .spawn(move || {
                match crate::platform::storage::unlock_and_mount_luks(&device_path, &passphrase) {
                    Ok(mp) => {
                        let _ = tx.send(UiEvent::VolumeMounted {
                            label,
                            mount_point: mp,
                        });
                    }
                    Err(message) => {
                        let _ = tx.send(UiEvent::VolumeMountFailed { label, message });
                    }
                }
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
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-unmount".to_string())
            .spawn(move || {
                let res = if eject {
                    crate::platform::storage::eject_block_device(&device_path, parent_disk.as_deref())
                } else {
                    crate::platform::storage::unmount_block_device(&device_path)
                };
                match res {
                    Ok(()) => {
                        let _ = tx.send(UiEvent::VolumeUnmounted {
                            label,
                            ejected: eject,
                        });
                    }
                    Err(message) => {
                        let _ = tx.send(UiEvent::VolumeUnmountFailed { label, message });
                    }
                }
            });
    }

    pub fn connect_network(&mut self, req: NetworkConnectRequest) {
        let label = req.display_label();
        self.state.status = tf!("Conectando em {label}…", "Connecting to {label}…");
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-net-connect".to_string())
            .spawn(move || match crate::platform::network::connect_network_share(&req) {
                Ok(mp) => {
                    let _ = tx.send(UiEvent::NetworkConnected {
                        label,
                        mount_point: mp,
                    });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::NetworkConnectFailed { label, message });
                }
            });
    }

    pub fn disconnect_network(&mut self, share: MountedNetworkShare) {
        let label = share.display_name.clone();
        self.state.status = tf!("Desconectando {label}…", "Disconnecting {label}…");
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-net-disconnect".to_string())
            .spawn(move || match crate::platform::network::disconnect_network_share(&share) {
                Ok(()) => {
                    let _ = tx.send(UiEvent::NetworkDisconnected { label });
                }
                Err(message) => {
                    let _ = tx.send(UiEvent::NetworkDisconnectFailed { label, message });
                }
            });
    }

    pub fn export_directory_tree_async(&mut self, target_dir: PathBuf, output_file: PathBuf) {
        self.state.status = t!("Exportando lista de pastas e subpastas…", "Exporting the list of folders and subfolders…").to_string();
        let show_hidden = self.state.show_hidden;
        let tx = self.tx.clone();
        let _ = thread::Builder::new()
            .name("gt-export-tree".to_string())
            .spawn(move || match export_directory_tree(&target_dir, &output_file, show_hidden) {
                Ok(stats) => {
                    let _ = tx.send(UiEvent::DirectoryTreeExported {
                        status: tf!(
                            "Lista exportada: {} pastas · {} arquivos em {}", "List exported: {} folders · {} files to {}",
                            format_integer(stats.folders),
                            format_integer(stats.files),
                            output_file.display()
                        ),
                        dialog_error: None,
                    });
                }
                Err(err) => {
                    let _ = tx.send(UiEvent::DirectoryTreeExported {
                        status: t!("Falha ao exportar lista de pastas.", "Failed to export the folder list.").to_string(),
                        dialog_error: Some(err.to_string()),
                    });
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
        (count, outcome)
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
                if (self.state.sort_column, self.state.sort_ascending) == order && self.state.search_text == filter
                {
                    self.state.visible = visible;
                    self.state.update_counts();
                } else {
                    self.state.recompute_visible();
                }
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
                if order == (self.state.sort_column, self.state.sort_ascending) {
                    self.state.visible = visible;
                    self.state.update_counts();
                } else {
                    self.state.recompute_visible();
                }
                out.search_finished = true;
                out.directory_loaded = true;
            }
            UiEvent::OperationProgress { version, progress } => {
                if let Some(task) = self.state.operation_mut(version) {
                    task.progress = Some(progress);
                }
            }
            UiEvent::OperationFinished { version, result } => {
                let mut summary_status = None;
                if let Some(task) = self.state.operation_mut(version) {
                    task.is_running = false;
                    task.cancel = None;
                    task.finished_at = Some(Timestamp::now());
                    task.error_count = result.final_progress.errors.max(result.errors.len() as u64)
                        as usize;
                    task.error_samples = result.errors.iter().take(200).cloned().collect();
                    task.progress = Some(result.final_progress.clone());
                    task.status_text = match result.final_progress.phase {
                        OperationPhase::Cancelled => t!("Cancelada", "Canceled").to_string(),
                        _ if task.error_count > 0 => {
                            tf!("Concluída com {} erro(s)", "Completed with {} error(s)", format_integer(task.error_count as u64))
                        }
                        _ => t!("Concluída", "Completed").to_string(),
                    };
                    summary_status = Some(match result.final_progress.phase {
                        OperationPhase::Cancelled => t!("Operação cancelada.", "Operation canceled.").to_string(),
                        _ if task.error_count > 0 => tf!(
                            "Concluído com {} erro(s) ({} arquivos).", "Completed with {} error(s) ({} files).",
                            format_integer(task.error_count as u64),
                            format_integer(result.final_progress.completed_files)
                        ),
                        _ => tf!(
                            "Operação concluída: {} arquivos · {} em {}.", "Operation completed: {} files · {} in {}.",
                            format_integer(result.final_progress.completed_files),
                            crate::core::models::format_size(result.final_progress.completed_bytes),
                            format_elapsed_precise(result.final_progress.elapsed)
                        ),
                    });
                }
                if let Some(s) = summary_status {
                    self.state.status = s;
                }
                out.operations_finished.push(version);
                if self.state.close_after_cancel && !self.state.has_running_operations() {
                    out.should_close_window = true;
                } else {
                    out.reload_directory = true;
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
                if let Some(task) = self.state.operation_mut(id) {
                    task.is_running = false;
                    task.cancel = None;
                    task.finished_at = Some(Timestamp::now());
                    task.status_text = status.clone();
                    if dialog_error.is_some() {
                        task.error_count = 1;
                    } else {
                        task.simple_percent = Some(100);
                    }
                }
                self.state.status = status;
                out.operations_finished.push(id);
                if let Some(err) = dialog_error {
                    out.dialog_error = Some(("7-Zip".to_string(), err));
                } else {
                    out.reload_directory = true;
                }
                if self.state.close_after_cancel && !self.state.has_running_operations() {
                    out.should_close_window = true;
                }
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
                if let Some(task) = self.state.operation_mut(id) {
                    task.is_running = false;
                    task.finished_at = Some(Timestamp::now());
                    task.status_text = status.clone();
                    if let Some(ref e) = dialog_error {
                        task.error_count = 1;
                        task.error_samples = vec![e.clone()];
                    }
                }
                self.state.status = status;
                out.operations_finished.push(id);
                if let Some(err) = dialog_error {
                    out.dialog_error = Some((
                        tf!("Operação como {}", "Operation as {}", crate::platform::elevation::elevation_label()),
                        err,
                    ));
                }
                if refresh {
                    out.reload_directory = true;
                }
            }
        }
    }
}

/// Lê uma pasta. Até 2 048 entradas: uma thread (mais rápido que coordenar);
/// acima disso, os nomes são lidos primeiro (`getdents64`, barato) e os metadados (`statx`)
/// em paralelo com rayon — pastas com centenas de milhares de arquivos abrem várias vezes mais rápido.
pub fn read_directory_parallel(
    path: &Path,
    show_hidden: bool,
    cancel: &CancelToken,
) -> std::io::Result<Vec<ExplorerItem>> {
    read_directory(path, show_hidden, cancel, |_| {}).map(|r| r.0)
}

fn read_directory(
    path: &Path,
    show_hidden: bool,
    cancel: &CancelToken,
    preview: impl FnOnce(Vec<ExplorerItem>),
) -> std::io::Result<(Vec<ExplorerItem>, usize)> {
    use rayon::prelude::*;
    use std::sync::atomic::AtomicUsize;
    let skipped = AtomicUsize::new(0);
    let build = |entry: fs::DirEntry| -> Option<ExplorerItem> {
        if cancel.is_cancelled() {
            return None;
        }
        let name = entry.file_name();
        if !show_hidden && name.as_encoded_bytes().first() == Some(&b'.') {
            return None;
        }
        let meta = entry
            .metadata()
            .map_err(|_| skipped.fetch_add(1, Ordering::Relaxed))
            .ok()?;
        let full = path.join(&name);
        let name = name.into_string().unwrap_or_else(|s| s.to_string_lossy().into_owned());
        if !show_hidden && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta)) {
            return None;
        }
        Some(ExplorerItem::from_metadata(full, name, &meta))
    };
    let mut entries = Vec::with_capacity(256);
    let mut items = Vec::new();
    let mut preview = Some(preview);
    let start = Instant::now();
    for entry in fs::read_dir(path)? {
        if cancel.is_cancelled() {
            return Ok((Vec::new(), 0));
        }
        match entry {
            Ok(e) => entries.push(e),
            Err(_) => {
                skipped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        if entries.len().is_multiple_of(256) && preview.is_some() && start.elapsed().as_millis() >= 30 {
            items.extend(entries.drain(..).filter_map(&build));
            if let Some(send) = preview.take() {
                send(items.clone());
            }
        }
        if entries.len() == 65536 {
            items.par_extend(entries.par_drain(..).with_min_len(128).filter_map(&build));
            if let Some(send) = preview.take() {
                send(items.iter().take(512).cloned().collect());
            }
        }
    }
    if entries.len() <= 1024 {
        items.extend(entries.into_iter().filter_map(build));
    } else {
        items.par_extend(entries.into_par_iter().with_min_len(128).filter_map(build));
    }
    Ok((items, skipped.into_inner()))
}
