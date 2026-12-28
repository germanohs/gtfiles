//! Leitura da pasta aberta e pesquisas, sempre em segundo plano.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::ExplorerController;
use crate::app::directory::Watch;
use crate::app::directory::read_directory;
use crate::app::search_service::FileSearchService;
use crate::app::state::{AppState, UiEvent};
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{
    ExplorerItem, SortColumn, directory_counts, format_integer, sort_indices,
};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{CompiledSearchQuery, SearchRequest};
use crate::core::search_results::ResultRows;

/// Liberar os textos e destaques de milhões de linhas pode bloquear a interface.
/// A lista pode estar em uso também por uma exportação ou ordenação em andamento.
pub(super) fn release_results(rows: &ResultRows, items: impl Send + 'static) {
    if rows.len() >= 100_000 {
        rayon::spawn(move || drop(items));
    }
}

/// Os itens e o texto da barra de status.
type Listing = (Vec<ExplorerItem>, String);

impl ExplorerController {
    pub fn start_advanced_search(&mut self, req: SearchRequest) -> Result<(), String> {
        let query = CompiledSearchQuery::compile(&req).map_err(|err| err.to_string())?;
        self.state.active_tab_mut().search_text = req.name_query.clone();
        self.start_load(
            self.state.active_tab().current_path.clone(),
            Some((req, query)),
        );
        Ok(())
    }

    pub fn cancel_search(&mut self) {
        if self.state.is_searching && self.state.active_tab().active_search_request.is_none() {
            // A busca rápida não entrega uma lista parcial. Reabre a pasta e
            // invalida até uma resposta já enfileirada para a busca cancelada.
            self.clear_search();
            return;
        }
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
        self.reload();
    }

    pub fn toggle_sort(&mut self, col: SortColumn) {
        let (_, ascending) = col.after(self.sort_order());
        self.set_sort(col, ascending);
    }

    /// Ordena a lista da pesquisa avançada; a mesma coluna de novo inverte.
    pub fn sort_results(&mut self, col: SortColumn) {
        let order = self.sort_order();
        let st = &mut self.state;
        st.result_order = col.after(st.result_order);
        st.result_rows = ResultRows::for_list(&st.all_items, &st.visible, order, st.result_order);
    }

    pub fn set_sort(&mut self, col: SortColumn, ascending: bool) {
        let tab = self.state.active_tab_mut();
        tab.sort_column = col;
        tab.sort_ascending = ascending;
        sort_indices(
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
        self.watch = None;
        if let Some(c) = self.state.nav_cancel.take() {
            c.cancel();
        }
        self.state.load_version += 1;
        // A aba anterior não é mais dona da lista, mesmo quando o filtro da
        // nova aba é inválido e não haverá resposta de uma nova leitura.
        self.state.load_started = None;
        self.state.search_progress = None;
        self.state.last_search_result = None;
        release_results(
            &self.state.result_rows,
            std::mem::take(&mut self.state.all_items),
        );
        self.state.result_rows = Default::default();
        self.state.visible = Arc::default();
        self.state.dir_count = 0;
        self.state.file_count = 0;
        self.state.visible_bytes = 0;
    }

    fn start_load(&mut self, path: PathBuf, active: Option<(SearchRequest, CompiledSearchQuery)>) {
        self.invalidate_load();
        let cancel = CancelToken::new();
        self.state.nav_cancel = Some(cancel.clone());
        self.state.is_loading = true;
        self.state.is_searching = active.is_some();
        self.state.load_started = Some(Instant::now());
        let started = match active {
            Some((req, query)) => self.search_files(path, req, query, cancel),
            None => self.list_or_filter(path, cancel),
        };
        if let Err(err) = started {
            let _ = self.tx.send(UiEvent::DirectoryLoadFailed {
                version: self.state.load_version,
                message: err.to_string(),
            });
        }
    }

    fn search_files(
        &mut self,
        path: PathBuf,
        req: SearchRequest,
        query: CompiledSearchQuery,
        cancel: CancelToken,
    ) -> io::Result<()> {
        let version = self.state.load_version;
        let order = self.sort_order();
        let result_order = self.state.result_order;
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
                result_rows: ResultRows::for_list(&items, &visible, order, result_order),
                items,
                visible,
                order,
                version,
                result,
                literal,
            })
        })
    }

    /// Lista a pasta. Com texto na barra de pesquisa e subpastas ligadas, procura pelo nome nelas.
    fn list_or_filter(&mut self, path: PathBuf, cancel: CancelToken) -> io::Result<()> {
        let version = self.state.load_version;
        let order = self.sort_order();
        let show_hidden = self.state.show_hidden;
        let search_text = self.state.active_tab().search_text.clone();
        let filtering = !search_text.trim().is_empty();
        let recursive = self.state.settings.search_subfolders && filtering;
        self.state.is_searching = recursive;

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
            let watch = if recursive { None } else { Watch::start(&path) };
            let matcher = FileSearchMatcher::compile(Some(&search_text), false);
            let listing = if recursive {
                Ok(search_names(path, &matcher, show_hidden, &cancel))
            } else {
                list_folder(&path, show_hidden, &cancel, |items| {
                    let _ = tx.send(UiEvent::DirectoryPreview { version, items });
                })
            };
            let (items, status) = match listing {
                Ok(listing) => listing?,
                Err(message) => return Some(UiEvent::DirectoryLoadFailed { version, message }),
            };
            let filter = (filtering && !recursive).then_some(&matcher);
            let visible = AppState::prepare_visible(&items, filter, order);
            Some(UiEvent::DirectoryLoaded {
                version,
                watch,
                prepared: (visible, order, search_text),
                items,
                status,
            })
        })
    }

    pub(crate) fn sort_order(&self) -> (SortColumn, bool) {
        let tab = self.state.active_tab();
        (tab.sort_column, tab.sort_ascending)
    }
}

/// Procura pelo nome nas subpastas. `None`: cancelada.
fn search_names(
    path: PathBuf,
    matcher: &FileSearchMatcher,
    show_hidden: bool,
    cancel: &CancelToken,
) -> Option<Listing> {
    let (items, failures, truncated) =
        FileSearchService::search_names(path, matcher, show_hidden, cancel);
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
    Some((items, status))
}

/// Lê a pasta, publicando o que já saiu quando ela é grande. `Ok(None)`: cancelada.
fn list_folder(
    path: &Path,
    show_hidden: bool,
    cancel: &CancelToken,
    preview: impl Fn(Vec<ExplorerItem>),
) -> Result<Option<Listing>, String> {
    let (items, skipped) =
        read_directory(path, show_hidden, cancel, Some(preview)).map_err(|err| {
            tf!(
                "Não foi possível ler a pasta: {err}",
                "Could not read the folder: {err}"
            )
        })?;
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let dirs = items.iter().filter(|item| item.is_directory).count();
    let mut status = directory_counts(dirs as u64, (items.len() - dirs) as u64);
    if skipped > 0 {
        status.push_str(&tf!(
            " · {skipped} falhas de leitura",
            " · {skipped} read failures"
        ));
    }
    Ok(Some((items, status)))
}
