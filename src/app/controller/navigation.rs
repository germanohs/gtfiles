use super::ExplorerController;
use crate::app::directory::read_directory;
use crate::app::search_service::FileSearchService;
use crate::app::state::{AppState, UiEvent};
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{ExplorerItem, SortColumn, format_integer};
use crate::core::network_models::{NetworkConnectRequest, parse_network_uri};
use crate::core::operation_progress::CancelToken;
use crate::core::paths::{expand_address, normalize_lexical};
use crate::core::search_query::{CompiledSearchQuery, SearchRequest};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

fn directory_counts(dirs: usize, files: usize) -> String {
    tf!(
        "{} pastas · {} arquivos",
        "{} folders · {} files",
        format_integer(dirs as u64),
        format_integer(files as u64)
    )
}

// Somente os dados necessários para desfazer o último passo se a leitura falhar.
enum Step {
    Visit { forward: Vec<PathBuf> },
    Back,
    Forward,
    Replace,
}

pub(super) struct PendingNavigation {
    version: u64,
    tab_id: u64,
    previous: PathBuf,
    step: Step,
}

impl ExplorerController {
    pub fn navigate_address(&mut self, raw: &str) -> Option<NetworkConnectRequest> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(net_req) = parse_network_uri(trimmed) {
            return Some(net_req);
        }
        let home = crate::platform::paths::home_dir();
        let path = expand_address(trimmed, &home, &self.state.active_tab().current_path);
        self.navigate(path, true);
        None
    }

    pub fn navigate(&mut self, path: PathBuf, remember: bool) {
        let full = normalize_lexical(&path);
        let tab = self.state.active_tab_mut();
        let step = if remember && full != tab.current_path {
            Step::Visit {
                forward: std::mem::take(&mut tab.forward_stack),
            }
        } else {
            Step::Replace
        };
        self.navigate_step(full, step);
    }

    fn navigate_step(&mut self, full: PathBuf, step: Step) {
        let tab = self.state.active_tab();
        if !self.state.is_loading
            && tab.search_text.is_empty()
            && tab.active_search_request.is_none()
        {
            let items = Arc::clone(&self.state.all_items);
            self.cache.remember(
                &self.state.active_tab().current_path,
                self.state.show_hidden,
                items,
            );
        }
        let tab = self.state.active_tab_mut();
        let previous = std::mem::replace(&mut tab.current_path, full.clone());
        match step {
            Step::Visit { .. } | Step::Forward => tab.back_stack.push(previous.clone()),
            Step::Back => tab.forward_stack.push(previous.clone()),
            Step::Replace => {}
        }
        let tab_id = tab.id;
        tab.active_search_request = None;
        tab.search_text.clear();
        self.state.last_search_result = None;
        let cached = self.cache.take(&full, self.state.show_hidden);
        self.load_directory(full);
        if let Some(items) = cached {
            self.state.all_items = items;
            self.state.recompute_visible();
        }
        self.pending_nav = Some(PendingNavigation {
            version: self.state.load_version,
            tab_id,
            previous,
            step,
        });
    }

    pub fn revert_failed_navigation(&mut self) -> bool {
        let Some(nav) = self.pending_nav.take() else {
            return false;
        };
        if self.state.load_version != nav.version || self.state.active_tab().id != nav.tab_id {
            return false;
        }
        let tab = self.state.active_tab_mut();
        if tab.current_path == nav.previous {
            return false;
        }
        // Uma entrada indisponível, já retirada da pilha de origem, não deve ser tentada de novo.
        match nav.step {
            Step::Visit { forward } => {
                tab.back_stack.pop();
                tab.forward_stack = forward;
            }
            Step::Back => {
                tab.forward_stack.pop();
            }
            Step::Forward => {
                tab.back_stack.pop();
            }
            Step::Replace => {}
        }
        tab.current_path = nav.previous;
        self.reload();
        true
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.state.active_tab_mut().back_stack.pop() {
            self.navigate_step(prev, Step::Back);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.state.active_tab_mut().forward_stack.pop() {
            self.navigate_step(next, Step::Forward);
        }
    }

    pub fn go_up(&mut self) {
        if let Some(parent) = self
            .state
            .active_tab()
            .current_path
            .parent()
            .map(Path::to_path_buf)
        {
            self.navigate(parent, true);
        }
    }

    pub fn reload(&mut self) {
        let path = self.state.active_tab().current_path.clone();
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
            if !self.state.active_tab().search_text.trim().is_empty()
                || self.state.active_tab().active_search_request.is_some()
            {
                self.reload();
            }
        }
    }

    pub fn set_search_text(&mut self, text: String) {
        self.state.active_tab_mut().search_text = text;
        if self.state.active_tab().active_search_request.is_some()
            || self.state.settings.search_subfolders
        {
            self.reload();
        } else {
            self.state.recompute_visible();
            let text = self.state.active_tab().search_text.trim();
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
        self.state.active_tab_mut().search_text = req.name_query.clone();
        self.state.last_search_result = None;
        self.start_load(
            self.state.active_tab().current_path.clone(),
            Some((req, query)),
        );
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
        let tab = self.state.active_tab_mut();
        tab.search_text.clear();
        tab.active_search_request = None;
        self.state.last_search_result = None;
        self.reload();
    }

    pub fn toggle_sort(&mut self, col: SortColumn) {
        let asc = if self.state.active_tab().sort_column == col {
            !self.state.active_tab().sort_ascending
        } else {
            true
        };
        self.set_sort(col, asc);
    }

    pub fn set_sort(&mut self, col: SortColumn, ascending: bool) {
        let tab = self.state.active_tab_mut();
        tab.sort_column = col;
        tab.sort_ascending = ascending;
        crate::core::models::sort_indices(
            &self.state.all_items,
            Arc::make_mut(&mut self.state.visible).as_mut_slice(),
            col,
            ascending,
        );
    }

    /// Carrega a pasta (ou pesquisa) em segundo plano.
    ///
    /// v4: pastas enormes têm os metadados lidos em paralelo (todas as threads) e a pesquisa
    /// simples por nome nas subpastas usa a varredura paralela de diretórios.
    pub fn load_directory(&mut self, path: PathBuf) {
        let active = if let Some(mut req) = self.state.active_tab().active_search_request.clone() {
            req.name_query
                .clone_from(&self.state.active_tab().search_text);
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
        self.state.all_items = Arc::default();
        self.state.visible = Arc::default();
        self.state.dir_count = 0;
        self.state.file_count = 0;
        self.state.visible_bytes = 0;

        let order = (
            self.state.active_tab().sort_column,
            self.state.active_tab().sort_ascending,
        );
        let started = if let Some((req, query)) = active {
            self.state.active_tab_mut().active_search_request = Some(req.clone());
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
                    result_rows: crate::core::search_results::ResultRows::build(&items, &visible),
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
            let search_text = self.state.active_tab().search_text.clone();
            let filtering = !search_text.trim().is_empty();
            let recursive = self.state.settings.search_subfolders && filtering;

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
                    crate::app::directory::Watch::start(&path)
                };
                let matcher = FileSearchMatcher::compile(Some(&search_text), false);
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
}
