//! Pesquisa de arquivos por nome, data e conteúdo.
mod counters;
mod run;

use jiff::Timestamp;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use self::counters::SearchCounters;
use self::run::SearchRun;
#[cfg(target_os = "linux")]
use crate::app::trigram;
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{ContentSearchSummary, ExplorerItem};
use crate::core::operation_progress::{CancelToken, PeriodicReporter};
use crate::core::parallel::{
    IoJob, WalkDecision, available_threads, recommended_io_threads, walk_roots,
};
use crate::core::paths::absolute_path;
use crate::core::search_query::{CompiledSearchQuery, SearchQueryError, SearchRequest};
#[cfg(any(target_os = "macos", windows))]
use crate::platform::fs_ops;

#[derive(Debug, Clone)]
pub struct FileSearchMatch {
    pub full_path: PathBuf,
    pub name: String,
    pub created: Option<Timestamp>,
    pub modified: Option<Timestamp>,
    pub length: u64,
    pub content_matches: Option<ContentSearchSummary>,
}

impl From<FileSearchMatch> for ExplorerItem {
    fn from(hit: FileSearchMatch) -> Self {
        Self {
            extension: Self::file_extension(&hit.full_path),
            full_path: hit.full_path,
            name: hit.name,
            is_directory: false,
            is_symlink: false,
            created: hit.created,
            modified: hit.modified,
            accessed: None,
            size: hit.length,
            content_matches: hit.content_matches,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileSearchProgress {
    pub examined_files: u64,
    pub found_files: usize,
    pub skipped_binary: u64,
    pub matching_lines: u64,
    pub elapsed: Duration,
}

#[derive(Debug, Clone)]
pub struct FileSearchResult {
    pub files: Vec<FileSearchMatch>,
    pub examined_files: u64,
    pub errors: u64,
    pub skipped_binary: u64,
    pub matching_lines: u64,
    pub elapsed: Duration,
    pub cancelled: bool,
    /// `true` quando o limite [`MAX_SEARCH_RESULTS`] foi atingido (proteção de memória).
    pub truncated: bool,
}

/// Limite de resultados mantidos em memória numa pesquisa (≈ 200–400 MiB no pior caso).
/// Acima disso a pesquisa para e informa resultado parcial, evitando estouro de memória
/// em buscas amplas como `*` sobre um disco inteiro.
pub const MAX_SEARCH_RESULTS: usize = 1_000_000;

fn merge_shards<T>(mut shards: Vec<Vec<T>>) -> Vec<T> {
    shards.retain(|items| !items.is_empty());
    if shards.len() == 1 {
        return shards.pop().unwrap();
    }
    let mut files = Vec::with_capacity(shards.iter().map(Vec::len).sum());
    for shard in shards {
        files.extend(shard);
    }
    files
}

pub struct FileSearchService;

impl FileSearchService {
    /// A busca rápida também mostra pastas e links, sem entrar em links.
    pub(super) fn search_names(
        root: PathBuf,
        matcher: &FileSearchMatcher,
        show_hidden: bool,
        cancel: &CancelToken,
    ) -> (Vec<ExplorerItem>, u64, bool) {
        let job = IoJob::start();
        let counters = SearchCounters::default();
        let shards = walk_roots(
            vec![root],
            job.budget(recommended_io_threads()),
            true,
            cancel,
            |_| true,
            |we, items: &mut Vec<ExplorerItem>| {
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
                let matches = matcher.matches(&name);
                // No macOS e no Windows uma pasta pode estar oculta sem ponto no nome.
                // Confira a pasta antes de descer, mesmo se só os filhos casarem.
                let check_folder = cfg!(any(target_os = "macos", windows))
                    && !show_hidden
                    && we.file_type.is_dir();
                if matches || check_folder {
                    let meta = match we.entry.metadata() {
                        Ok(meta) => meta,
                        Err(err) => {
                            counters.errors.record(&we.path(), err);
                            return if check_folder {
                                WalkDecision::Skip
                            } else {
                                decision
                            };
                        }
                    };
                    #[cfg(any(target_os = "macos", windows))]
                    if !show_hidden && fs_ops::is_hidden_entry(&name, Some(&meta)) {
                        return WalkDecision::Skip;
                    }
                    if !matches {
                        return decision;
                    }
                    if counters.claim(None, cancel) {
                        items.push(ExplorerItem::from_metadata(
                            we.path(),
                            name.into_owned(),
                            &meta,
                        ));
                    }
                }
                decision
            },
            |path, err| counters.errors.record(path, err),
        );
        let truncated = counters.truncated.load(Ordering::Relaxed);
        (merge_shards(shards), counters.errors.count(), truncated)
    }

    /// Busca com fila limitada e buffers reutilizados por leitor.
    pub fn search<F>(
        path: &Path,
        request: &SearchRequest,
        cancel: CancelToken,
        on_progress: Option<F>,
    ) -> Result<FileSearchResult, SearchQueryError>
    where
        F: Fn(FileSearchProgress) + Send + Sync + 'static,
    {
        let query = CompiledSearchQuery::compile(request)?;
        Self::search_compiled(path, request, query, cancel, on_progress)
    }

    pub(super) fn search_compiled<F>(
        path: &Path,
        request: &SearchRequest,
        query: CompiledSearchQuery,
        cancel: CancelToken,
        on_progress: Option<F>,
    ) -> Result<FileSearchResult, SearchQueryError>
    where
        F: Fn(FileSearchProgress) + Send + Sync + 'static,
    {
        let started = Instant::now();
        let job = IoJob::start();
        let root = absolute_path(path);

        let counters = Arc::new(SearchCounters::default());
        let cb = on_progress.map(Arc::new);
        let reporter = cb.as_ref().map(|cb| {
            let cb = Arc::clone(cb);
            let counters = Arc::clone(&counters);
            cb(counters.snapshot(started));
            PeriodicReporter::start("gt-search-reporter", 1, move || {
                cb(counters.snapshot(started));
            })
        });

        let walk_threads = if request.search_subfolders {
            job.budget(available_threads().clamp(2, 16))
        } else {
            1
        };
        #[cfg(target_os = "linux")]
        let index = if request.use_index && query.is_literal_content() {
            trigram::Index::open(&root, query.literal_content())
        } else {
            None
        };
        let search = SearchRun {
            request,
            query: &query,
            cancel: &cancel,
            counters: &counters,
            #[cfg(target_os = "linux")]
            index: index.as_ref(),
        };
        let shards = if cancel.is_cancelled() {
            Vec::new()
        } else {
            search.run(root, walk_threads, job.budget(request.content_workers))?
        };
        #[cfg(target_os = "linux")]
        if let Some(index) = index
            && !cancel.is_cancelled()
        {
            // Um erro ao gravar o cache não invalida os resultados já conferidos.
            let _ = index.save(&cancel);
        }
        let files = merge_shards(shards);
        drop(reporter);
        if let Some(cb) = cb {
            cb(counters.snapshot(started));
        }
        let truncated = counters.truncated.load(Ordering::Relaxed);
        Ok(FileSearchResult {
            files,
            examined_files: counters.examined.load(Ordering::Relaxed),
            errors: counters.errors.count(),
            skipped_binary: counters.skipped_binary.load(Ordering::Relaxed),
            matching_lines: counters.matching_lines.load(Ordering::Relaxed),
            elapsed: started.elapsed(),
            cancelled: cancel.is_cancelled() && !truncated,
            truncated,
        })
    }
}
