use crate::app::content_reader::{
    ContentReadError, TextContentReader, is_binary_skip_error, is_document_path,
};
use crate::app::find_text_worker::FindTextContentWorker;
use crate::core::binary_filter::is_skippable_binary_extension;
use crate::core::matcher::FileSearchMatcher;
use crate::core::models::{ContentSearchSummary, ExplorerItem, compare_ci};
use crate::core::operation_progress::{CancelToken, PeriodicReporter};
use crate::core::parallel::{IoJob, ScanErrors, WalkDecision, recommended_io_threads, walk_roots};
use crate::core::paths::absolute_path;
use crate::core::search_query::{
    CompiledSearchQuery, ContentSearchMode, SearchQueryError, SearchRequest,
};
use crossbeam_channel::{Receiver, Sender, bounded};
use jiff::Timestamp;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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
    pub errors: u64,
    pub skipped_binary: u64,
    pub matching_lines: u64,
    pub elapsed: Duration,
    pub current_path: String,
}

#[derive(Debug, Clone)]
pub struct FileSearchResult {
    pub files: Vec<FileSearchMatch>,
    pub examined_files: u64,
    pub errors: u64,
    pub skipped_binary: u64,
    pub error_examples: Vec<String>,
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

/// Candidatos à leitura de conteúdo viajam em lotes da varredura para os leitores: um por um, cada
/// arquivo custava um acorda-e-dorme de thread na fila, mais caro que ler o próprio arquivo.
const CANDIDATE_BATCH_FILES: usize = 64;
/// Um lote fecha antes disso quando já soma este tanto de bytes, para que arquivos grandes não
/// fiquem em fila atrás de um único leitor.
const CANDIDATE_BATCH_BYTES: u64 = 1024 * 1024;
/// Lotes na fila: limita a memória (no máximo uns 2 mil candidatos à espera) e segura a varredura
/// quando os leitores não dão conta.
const CANDIDATE_QUEUE_BATCHES: usize = 32;
// Charge actual preview capacities, including spans, separately from the row limit.
const PREVIEW_BUDGET: u64 = 384 << 20;
fn reserve_preview(summary: &ContentSearchSummary, used: &AtomicU64) -> bool {
    let bytes = summary.lines.capacity()
        * std::mem::size_of::<crate::core::models::ContentMatchLine>()
        + summary
            .lines
            .iter()
            .map(|l| {
                l.text.capacity() + l.matches.capacity() * std::mem::size_of::<(usize, usize)>()
            })
            .sum::<usize>();
    used.fetch_add(bytes as u64, Ordering::Relaxed)
        .saturating_add(bytes as u64)
        <= PREVIEW_BUDGET
}

#[derive(Default)]
struct SearchCounters {
    examined: AtomicU64,
    found: AtomicU64,
    matching_lines: AtomicU64,
    skipped_binary: AtomicU64,
    preview_bytes: AtomicU64,
    truncated: AtomicBool,
    errors: ScanErrors,
    current: Mutex<String>,
}

impl SearchCounters {
    fn snapshot(&self, started: Instant) -> FileSearchProgress {
        FileSearchProgress {
            examined_files: self.examined.load(Ordering::Relaxed),
            found_files: self.found.load(Ordering::Relaxed) as usize,
            errors: self.errors.count(),
            skipped_binary: self.skipped_binary.load(Ordering::Relaxed),
            matching_lines: self.matching_lines.load(Ordering::Relaxed),
            elapsed: started.elapsed(),
            current_path: self.current.lock().unwrap().clone(),
        }
    }

    fn set_current(&self, path: &Path) {
        if let Ok(mut current) = self.current.try_lock() {
            current.clear();
            current.push_str(&path.to_string_lossy());
        }
    }

    // O progresso conta apenas resultados aceitos dentro dos dois limites de memória.
    fn claim(&self, preview: Option<&ContentSearchSummary>, cancel: &CancelToken) -> Option<u64> {
        if preview.is_none_or(|p| reserve_preview(p, &self.preview_bytes))
            && let Ok(previous) = self
                .found
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < MAX_SEARCH_RESULTS as u64).then_some(n + 1)
                })
        {
            return Some(previous);
        }
        self.truncated.store(true, Ordering::Relaxed);
        cancel.cancel();
        None
    }
}

#[derive(Default)]
struct Batch {
    unreported: u64,
    files: Vec<FileSearchMatch>,
    bytes: u64,
    since: Option<Instant>,
}
impl Batch {
    fn push(&mut self, candidate: FileSearchMatch, limit: usize) -> Option<Vec<FileSearchMatch>> {
        let age = self.since.get_or_insert_with(Instant::now).elapsed();
        self.bytes = self.bytes.saturating_add(candidate.length);
        self.files.push(candidate);
        if self.files.len() >= limit
            || self.bytes >= CANDIDATE_BATCH_BYTES
            || age >= Duration::from_millis(25)
        {
            self.bytes = 0;
            self.since = None;
            return Some(std::mem::take(&mut self.files));
        }
        None
    }
}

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
                    if !show_hidden && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta))
                    {
                        return WalkDecision::Skip;
                    }
                    if !matches {
                        return decision;
                    }
                    if counters.claim(None, cancel).is_some() {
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

        let counters = Arc::new(SearchCounters {
            current: Mutex::new(root.to_string_lossy().into_owned()),
            ..Default::default()
        });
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
            job.budget(crate::core::parallel::available_threads().clamp(2, 16))
        } else {
            1
        };
        #[cfg(target_os = "linux")]
        let index = if request.use_index && query.is_literal_content() {
            super::trigram::Index::open(&root, query.literal_content(), walk_threads)
        } else {
            None
        };
        let search = SearchRun {
            request,
            query: &query,
            cancel: &cancel,
            counters: &counters,
            report_progress: cb.is_some(),
            #[cfg(target_os = "linux")]
            index: index.as_ref(),
        };
        let shards = if cancel.is_cancelled() {
            Vec::new()
        } else if query.has_contents() {
            search.search_contents(root, walk_threads, job.budget(request.content_workers))?
        } else {
            search.scan(root, walk_threads, None)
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
            error_examples: counters.errors.samples(),
            matching_lines: counters.matching_lines.load(Ordering::Relaxed),
            elapsed: started.elapsed(),
            cancelled: cancel.is_cancelled() && !truncated,
            truncated,
        })
    }
}

/// Dados emprestados durante a busca. Os leitores terminam antes de devolver o resultado.
struct SearchRun<'a> {
    request: &'a SearchRequest,
    query: &'a CompiledSearchQuery,
    cancel: &'a CancelToken,
    counters: &'a SearchCounters,
    report_progress: bool,
    #[cfg(target_os = "linux")]
    index: Option<&'a super::trigram::Index>,
}

type Candidates = Vec<FileSearchMatch>;

impl SearchRun<'_> {
    fn search_contents(
        &self,
        root: PathBuf,
        scanners: usize,
        readers: usize,
    ) -> Result<Vec<Candidates>, SearchQueryError> {
        let request = self.request;
        let stream_regex = request.contents_mode == ContentSearchMode::RegularExpression
            && super::regex_stream::line_local(&request.contents_query, request.match_case);
        let failed = || {
            SearchQueryError(
                t!("Falha nos leitores da pesquisa", "Search worker failure").to_owned(),
            )
        };
        thread::scope(|scope| {
            // Nenhum receptor fica com o produtor. Se todos os leitores saírem
            // por erro ou cancelamento, até o envio para a fila cheia é liberado.
            let (tx, rx) = bounded(CANDIDATE_QUEUE_BATCHES);
            let mut handles = Vec::new();
            for id in 0..readers {
                let rx = rx.clone();
                if let Ok(handle) = thread::Builder::new()
                    .name(format!("gt-search-worker-{id}"))
                    .spawn_scoped(scope, move || self.read_batches(rx, stream_regex))
                {
                    handles.push(handle);
                }
            }
            drop(rx);
            if handles.is_empty() {
                return Err(failed());
            }
            self.scan(root, scanners, Some((&tx, handles.len())));
            drop(tx);
            let mut hits = Vec::with_capacity(handles.len());
            let count = handles.len();
            for handle in handles {
                if let Ok(files) = handle.join() {
                    hits.push(files);
                }
            }
            if hits.len() == count {
                Ok(hits)
            } else {
                Err(failed())
            }
        })
    }

    fn read_batches(&self, rx: Receiver<Candidates>, stream_regex: bool) -> Candidates {
        let options = self.request;
        // Cada leitor de regex possui seu cache de execução. A busca literal
        // compartilha a consulta e usa um único conjunto de buffers por leitor.
        let local = (!self.query.is_literal_content()).then(|| self.query.clone());
        let query = local.as_ref().unwrap_or(self.query);
        let mut literal = query.literal_matcher().map(|matcher| {
            FindTextContentWorker::from_matcher(
                query.literal_content(),
                options.match_case,
                query.whole_word(),
                options.content_encoding,
                matcher.clone(),
            )
        });
        let mut regex_buffer = stream_regex.then(Vec::new);
        let mut hits = Vec::new();
        for batch in rx {
            if self.report_progress
                && let Some(first) = batch.first()
            {
                self.counters.set_current(&first.full_path);
            }
            for mut file in batch {
                if self.cancel.is_cancelled() {
                    return hits;
                }
                let result = self.read_file(&file, query, literal.as_mut(), regex_buffer.as_mut());
                match result {
                    Ok(Some(summary)) => {
                        if self.counters.claim(Some(&summary), self.cancel).is_none() {
                            return hits;
                        }
                        self.counters
                            .matching_lines
                            .fetch_add(summary.matching_lines, Ordering::Relaxed);
                        file.name = file
                            .full_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        file.content_matches = Some(summary);
                        hits.push(file);
                    }
                    Ok(None) => {}
                    Err(ContentReadError::Cancelled) => return hits,
                    Err(err) if is_binary_skip_error(&err) => {
                        self.counters.skipped_binary.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(err) => self.counters.errors.record(&file.full_path, err),
                }
            }
        }
        hits
    }

    fn read_file(
        &self,
        file: &FileSearchMatch,
        query: &CompiledSearchQuery,
        literal: Option<&mut FindTextContentWorker>,
        regex_buffer: Option<&mut Vec<u8>>,
    ) -> Result<Option<ContentSearchSummary>, ContentReadError> {
        let path = &file.full_path;
        let encoding = self.request.content_encoding;
        let read =
            || TextContentReader::read(path, self.request.search_documents, encoding, self.cancel);
        if let Some(worker) = literal {
            let summary = if is_document_path(path) {
                worker.search_text(&read()?, self.cancel)?
            } else {
                worker.search_file(path, self.cancel)?
            };
            return Ok((summary.matching_lines > 0).then_some(summary));
        }
        if let Some(buffer) = regex_buffer
            && file.length >= 1024 * 1024
            && !is_document_path(path)
            && let Some(summary) =
                super::regex_stream::scan(path, encoding, query, self.cancel, buffer)?
        {
            return Ok((summary.matching_lines > 0).then_some(summary));
        }
        let text = read()?;
        Ok(query.preview_if_matched(&text))
    }

    /// Sem filtro de conteúdo o próprio leitor da pasta acumula os resultados.
    /// Com filtro, ele envia lotes limitados para a fila dos leitores de conteúdo.
    fn scan(
        &self,
        root: PathBuf,
        threads: usize,
        queue: Option<(&Sender<Candidates>, usize)>,
    ) -> Vec<Candidates> {
        let (request, counters, query) = (self.request, self.counters, self.query);
        let batches = walk_roots(
            vec![root],
            threads,
            request.search_subfolders,
            self.cancel,
            |_| true,
            |we, batch: &mut Batch| {
                let entry = we.entry;
                let ft = we.file_type;
                let name_os = entry.file_name();
                let name = name_os.to_string_lossy();
                if !request.show_hidden && name.starts_with('.') {
                    return WalkDecision::Skip;
                }
                if ft.is_symlink() {
                    return WalkDecision::Skip;
                }
                if ft.is_dir() {
                    #[cfg(any(target_os = "macos", windows))]
                    if request.search_subfolders
                        && !request.show_hidden
                        && crate::platform::fs_ops::is_hidden_dir_entry(entry)
                    {
                        return WalkDecision::Skip;
                    }
                    return WalkDecision::Descend;
                }
                if !ft.is_file() {
                    return WalkDecision::Skip;
                }
                // Um incremento global por grupo evita disputar o contador a cada nome.
                batch.unreported += 1;
                if batch.unreported == 64 {
                    counters
                        .examined
                        .fetch_add(batch.unreported, Ordering::Relaxed);
                    batch.unreported = 0;
                }
                // Filtro de nome antes de `entry.metadata()` economiza `statx`.
                if !query.matches_name(&name) {
                    return WalkDecision::Skip;
                }
                let entry_path = entry.path();
                // Camada 1 do FindTextInFilesRust2: pula extensões binárias antes de `statx`/`open()`.
                if query.has_contents()
                    && is_skippable_binary_extension(&entry_path, request.search_documents)
                {
                    counters.skipped_binary.fetch_add(1, Ordering::Relaxed);
                    return WalkDecision::Skip;
                }
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(err) => {
                        counters.errors.record(&entry_path, err);
                        return WalkDecision::Skip;
                    }
                };
                #[cfg(any(target_os = "macos", windows))]
                if !request.show_hidden
                    && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta))
                {
                    return WalkDecision::Skip;
                }
                let modified = meta.modified().ok();
                let created = meta.created().ok();
                let accessed = meta.accessed().ok();
                if !query.matches_dates(modified, created, accessed) {
                    return WalkDecision::Skip;
                }
                #[cfg(target_os = "linux")]
                if let Some(idx) = self.index
                    && !is_document_path(&entry_path)
                    && !idx.possible(&entry_path, &meta, we.worker_id)
                {
                    return WalkDecision::Skip;
                }
                let candidate = FileSearchMatch {
                    full_path: entry_path,
                    // Most literal candidates never match. Materialize their
                    // display name only when a reader retains a result.
                    name: if query.has_contents() {
                        String::new()
                    } else {
                        name_os
                            .into_string()
                            .unwrap_or_else(|s| s.to_string_lossy().into_owned())
                    },
                    created: created.and_then(|t| Timestamp::try_from(t).ok()),
                    modified: modified.and_then(|t| Timestamp::try_from(t).ok()),
                    length: meta.len(),
                    content_matches: None,
                };
                if let Some((tx, readers)) = queue {
                    let limit = if tx.len() < readers / 2 {
                        16
                    } else {
                        CANDIDATE_BATCH_FILES
                    };
                    if let Some(files) = batch.push(candidate, limit) {
                        let _ = tx.send(files);
                    }
                } else if let Some(previous) = counters.claim(None, self.cancel) {
                    if self.report_progress && previous.is_multiple_of(128) {
                        counters.set_current(&candidate.full_path);
                    }
                    batch.files.push(candidate);
                }
                WalkDecision::Skip
            },
            |path, err| counters.errors.record(path, err),
        );
        let mut hits = Vec::new();
        for batch in batches {
            counters
                .examined
                .fetch_add(batch.unreported, Ordering::Relaxed);
            if !batch.files.is_empty() {
                if let Some((tx, _)) = queue {
                    let _ = tx.send(batch.files);
                } else {
                    hits.push(batch.files);
                }
            }
        }
        hits
    }
}

/// Exporta resultados de pesquisa para arquivo texto (herdado do `FindTextInFilesRust2`):
/// `include_lines = true` escreve arquivo + linhas correspondentes numeradas;
/// `include_lines = false` escreve somente a lista de caminhos encontrados.
pub fn export_search_results(
    path: &Path,
    items: &[ExplorerItem],
    include_lines: bool,
) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    for item in items {
        writeln!(writer, "{}", item.full_path.display())?;
        if include_lines && let Some(ref summary) = item.content_matches {
            for line in &summary.lines {
                writeln!(
                    writer,
                    "{}",
                    tf!(
                        "\tLinha {}: {}",
                        "\tLine {}: {}",
                        line.line_number,
                        line.text
                    )
                )?;
            }
            if !summary.lines.is_empty() {
                writeln!(writer)?;
            }
        }
    }
    writer.flush()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirectoryTreeExportStats {
    pub folders: u64,
    pub files: u64,
    pub symlinks: u64,
    pub errors: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeEntryKind {
    Folder,
    File,
    Symlink,
}

fn collect_directory_tree_entries(
    dir: &Path,
    include_hidden: bool,
    entries: &mut Vec<(TreeEntryKind, PathBuf)>,
    stats: &mut DirectoryTreeExportStats,
) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        stats.errors += 1;
        return;
    };

    let mut non_dirs: Vec<(String, TreeEntryKind, PathBuf)> = Vec::new();
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();

    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            stats.errors += 1;
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            stats.errors += 1;
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        #[cfg(any(target_os = "macos", windows))]
        if !include_hidden && crate::platform::fs_ops::is_hidden_dir_entry(&entry) {
            continue;
        }
        let path = entry.path();
        if ft.is_symlink() {
            non_dirs.push((name, TreeEntryKind::Symlink, path));
        } else if ft.is_dir() {
            dirs.push((name, path));
        } else {
            non_dirs.push((name, TreeEntryKind::File, path));
        }
    }

    non_dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));
    dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));

    for (_, kind, path) in non_dirs {
        match kind {
            TreeEntryKind::File => stats.files += 1,
            TreeEntryKind::Symlink => stats.symlinks += 1,
            TreeEntryKind::Folder => {}
        }
        entries.push((kind, path));
    }

    for (_, path) in dirs {
        stats.folders += 1;
        entries.push((TreeEntryKind::Folder, path.clone()));
        collect_directory_tree_entries(&path, include_hidden, entries, stats);
    }
}

/// Exporta em texto UTF-8 uma listagem recursiva ordenada (pastas e arquivos) de `root`
/// e todas as suas subpastas, sem seguir links simbólicos.
pub fn export_directory_tree(
    root: &Path,
    output_path: &Path,
    include_hidden: bool,
) -> std::io::Result<DirectoryTreeExportStats> {
    if !root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            tf!(
                "Pasta inválida ou inexistente: {}",
                "Invalid or missing folder: {}",
                root.display()
            ),
        ));
    }

    let mut entries = Vec::new();
    let mut stats = DirectoryTreeExportStats::default();
    collect_directory_tree_entries(root, include_hidden, &mut entries, &mut stats);

    let file = File::create(output_path)?;
    let mut writer = BufWriter::new(file);

    writeln!(writer, "{}", tf!("Pasta: {}", "Folder: {}", root.display()))?;
    let mut summary = tf!(
        "Total: {} pasta(s) · {} arquivo(s)",
        "Total: {} folder(s) · {} file(s)",
        stats.folders,
        stats.files
    );
    if stats.symlinks > 0 {
        summary.push_str(&tf!(
            " · {} link(s) simbólico(s)",
            " · {} symbolic link(s)",
            stats.symlinks
        ));
    }
    if stats.errors > 0 {
        summary.push_str(&tf!(
            " · {} erro(s) de leitura",
            " · {} read error(s)",
            stats.errors
        ));
    }
    writeln!(writer, "{summary}")?;
    writeln!(
        writer,
        "--------------------------------------------------------------------------------"
    )?;

    for (kind, path) in &entries {
        let tag = match kind {
            TreeEntryKind::Folder => t!("[PASTA]  ", "[FOLDER] "),
            TreeEntryKind::File => t!("[ARQUIVO]", "[FILE]   "),
            TreeEntryKind::Symlink => "[LINK]   ",
        };
        writeln!(writer, "{tag} {}", path.display())?;
    }

    writer.flush()?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaching_the_limit_releases_content_readers_and_scanners() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..128 {
            fs::write(dir.path().join(format!("{i}.txt")), "encontrado").unwrap();
        }
        let request = SearchRequest {
            contents_query: "encontrado".into(),
            search_subfolders: true,
            ..Default::default()
        };
        let query = CompiledSearchQuery::compile(&request).unwrap();
        let counters = SearchCounters {
            found: AtomicU64::new(MAX_SEARCH_RESULTS as u64 - 1),
            ..Default::default()
        };
        let cancel = CancelToken::new();
        let run = SearchRun {
            request: &request,
            query: &query,
            cancel: &cancel,
            counters: &counters,
            report_progress: false,
            #[cfg(target_os = "linux")]
            index: None,
        };
        let hits = run.search_contents(dir.path().to_owned(), 4, 2).unwrap();
        assert_eq!(hits.iter().map(Vec::len).sum::<usize>(), 1);
        assert_eq!(counters.matching_lines.load(Ordering::Relaxed), 1);
        assert_eq!(
            counters.found.load(Ordering::Relaxed),
            MAX_SEARCH_RESULTS as u64
        );
        assert!(counters.truncated.load(Ordering::Relaxed));
        assert!(cancel.is_cancelled());
    }
}
