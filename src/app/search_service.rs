use crate::app::content_reader::{is_binary_skip_error, is_document_path, ContentReadError, TextContentReader};
use crate::app::find_text_worker::FindTextContentWorker;
use crate::core::binary_filter::is_skippable_binary_extension;
use crate::core::models::{compare_ci, ContentSearchSummary, ExplorerItem};
use crate::core::operation_progress::CancelToken;
use crate::core::paths::fallback_root;
use crate::core::search_query::{CompiledSearchQuery, SearchQueryError, SearchRequest};
use crossbeam_channel::{bounded, RecvTimeoutError};
use jiff::Timestamp;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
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
    let bytes = summary.lines.capacity() * std::mem::size_of::<crate::core::models::ContentMatchLine>()
        + summary
            .lines
            .iter()
            .map(|l| l.text.capacity() + l.matches.capacity() * std::mem::size_of::<(usize, usize)>())
            .sum::<usize>();
    used.fetch_add(bytes as u64, Ordering::Relaxed)
        .saturating_add(bytes as u64)
        <= PREVIEW_BUDGET
}

// The counter is also shown by the progress UI. Never count a rejected hit.
fn claim_result(count: &AtomicU64) -> Option<u64> {
    count.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        (n < MAX_SEARCH_RESULTS as u64).then_some(n + 1)
    }).ok()
}

#[derive(Default)]
struct Batch {
    files: Vec<FileSearchMatch>,
    bytes: u64,
    since: Option<Instant>,
}
impl Batch {
    fn push(&mut self, candidate: FileSearchMatch, limit: usize) -> Option<Vec<FileSearchMatch>> {
        let age = self.since.get_or_insert_with(Instant::now).elapsed();
        self.bytes = self.bytes.saturating_add(candidate.length);
        self.files.push(candidate);
        if self.files.len() >= limit || self.bytes >= CANDIDATE_BATCH_BYTES || age >= Duration::from_millis(25) {
            return Some(std::mem::take(self).files);
        }
        None
    }
}

pub struct FileSearchService;

impl FileSearchService {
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
        let started = Instant::now();
        let job = crate::parallel::IoJob::start();
        let root = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_else(|_| fallback_root()).join(path)
        };

        let error_examples = Arc::new(Mutex::new(Vec::<String>::new()));
        let examined = Arc::new(AtomicU64::new(0));
        let matching_lines = Arc::new(AtomicU64::new(0));
        let errors = Arc::new(AtomicU64::new(0));
        let skipped_binary = Arc::new(AtomicU64::new(0));
        let truncated = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let current = Arc::new(Mutex::new(root.to_string_lossy().into_owned()));
        let cb: Option<Arc<dyn Fn(FileSearchProgress) + Send + Sync>> = on_progress.map(|f| Arc::new(f) as _);

        let record_error = {
            let errors = Arc::clone(&errors);
            let error_examples = Arc::clone(&error_examples);
            move |item: &Path, msg: String| {
                let count = errors.fetch_add(1, Ordering::Relaxed) + 1;
                if count <= 12 {
                    let mut guard = error_examples.lock().unwrap();
                    if guard.len() < 12 {
                        guard.push(format!("{}: {msg}", item.display()));
                    }
                }
            }
        };

        let found_count = Arc::new(AtomicU64::new(0));
        let publish = {
            let found_count = Arc::clone(&found_count);
            let examined = Arc::clone(&examined);
            let errors = Arc::clone(&errors);
            let skipped_binary = Arc::clone(&skipped_binary);
            let matching_lines = Arc::clone(&matching_lines);
            let current = Arc::clone(&current);
            let cb = cb.clone();
            move || {
                if let Some(ref f) = cb {
                    f(FileSearchProgress {
                        examined_files: examined.load(Ordering::Relaxed),
                        found_files: found_count.load(Ordering::Relaxed) as usize,
                        errors: errors.load(Ordering::Relaxed),
                        skipped_binary: skipped_binary.load(Ordering::Relaxed),
                        matching_lines: matching_lines.load(Ordering::Relaxed),
                        elapsed: started.elapsed(),
                        current_path: current.lock().unwrap().clone(),
                    });
                }
            }
        };

        let report_stop = Arc::new((Mutex::new(false), Condvar::new()));
        let report_thread = cb.as_ref().map(|_| {
            let publish = publish.clone();
            let stop = Arc::clone(&report_stop);
            thread::Builder::new()
                .name("gt-search-reporter".to_string())
                .spawn(move || {
                    let (lock, cvar) = &*stop;
                    let mut stopped = lock.lock().unwrap();
                    while !*stopped {
                        let (guard, timeout) = cvar.wait_timeout(stopped, Duration::from_secs(1)).unwrap();
                        stopped = guard;
                        if *stopped {
                            break;
                        }
                        if timeout.timed_out() {
                            drop(stopped);
                            publish();
                            stopped = lock.lock().unwrap();
                        }
                    }
                })
                .ok()
        });

        publish();

        let (tx, rx) = bounded::<Vec<FileSearchMatch>>(CANDIDATE_QUEUE_BATCHES);
        let mut reader_handles = Vec::new();
        let progress_enabled = cb.is_some();
        let preview_bytes = Arc::new(AtomicU64::new(0));
        let mut reader_failed = false;
        if query.has_contents() {
            let worker_count = job.budget(request.content_workers);
            let match_case = request.match_case;
            let stream_regex = request.contents_mode == crate::search_query::ContentSearchMode::RegularExpression
                && super::regex_stream::line_local(&request.contents_query, match_case);
            let whole_word = query.whole_word();
            let content_encoding = request.content_encoding;
            let search_documents = request.search_documents;
            for idx in 0..worker_count {
                let rx = rx.clone();
                // Regex clones share automata but have independent scratch caches.
                let query = query.clone();
                let preview_bytes = Arc::clone(&preview_bytes);
                let cancel = cancel.clone();
                let found_count = Arc::clone(&found_count);
                let matching_lines = Arc::clone(&matching_lines);
                let skipped_binary = Arc::clone(&skipped_binary);
                let current = Arc::clone(&current);
                let record_error = record_error.clone();
                let truncated = Arc::clone(&truncated);

                if let Ok(h) = thread::Builder::new()
                    .name(format!("gt-search-worker-{idx}"))
                    .spawn(move || {
                        let mut literal_worker = if query.is_literal_content() {
                            FindTextContentWorker::with_options(
                                query.literal_content(),
                                match_case,
                                whole_word,
                                content_encoding,
                            )
                            .ok()
                        } else {
                            None
                        };

                        // Each reader owns its output. Only the budgets and progress
                        // counters are shared, even for a hit in every file.
                        let mut local_hits = Vec::new();
                        let mut batch = Vec::new().into_iter();
                        while !cancel.is_cancelled() {
                            let Some(file) = batch.next() else {
                                match rx.recv_timeout(Duration::from_millis(25)) {
                                    Ok(files) => batch = files.into_iter(),
                                    Err(RecvTimeoutError::Timeout) => {}
                                    Err(RecvTimeoutError::Disconnected) => break,
                                }
                                continue;
                            };
                            if progress_enabled
                                && batch.len() == 0
                                && let Ok(mut cur) = current.try_lock()
                            {
                                cur.clear();
                                cur.push_str(&file.full_path.to_string_lossy());
                            }

                            let result = if let Some(ref mut worker) = literal_worker {
                                let m = if is_document_path(&file.full_path) {
                                    TextContentReader::read(
                                        &file.full_path,
                                        search_documents,
                                        content_encoding,
                                        &cancel,
                                    )
                                    .and_then(|text| worker.search_text(&text, &cancel))
                                } else {
                                    worker.search_file(&file.full_path, &cancel)
                                };
                                m.map(|s| (s.matching_lines > 0).then_some(s))
                            } else {
                                let standard = || {
                                    TextContentReader::read(
                                        &file.full_path,
                                        search_documents,
                                        content_encoding,
                                        &cancel,
                                    )
                                    .map(|text| {
                                        if query.matches_content(&text) {
                                            query.extract_content_preview(&text)
                                        } else {
                                            None
                                        }
                                    })
                                };
                                if stream_regex && file.length >= 1024 * 1024 && !is_document_path(&file.full_path)
                                {
                                    match super::regex_stream::scan(
                                        &file.full_path,
                                        content_encoding,
                                        &query,
                                        &cancel,
                                    ) {
                                        Ok(Some(summary)) => Ok((summary.matching_lines > 0).then_some(summary)),
                                        Ok(None) => standard(),
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    standard()
                                }
                            };
                            match result {
                                Ok(Some(matches)) => {
                                    if !reserve_preview(&matches, &preview_bytes)
                                        || claim_result(&found_count).is_none()
                                    {
                                        truncated.store(true, Ordering::Relaxed);
                                        cancel.cancel();
                                        break;
                                    }
                                    matching_lines.fetch_add(matches.matching_lines, Ordering::Relaxed);
                                    let mut file = file;
                                    file.name = file.full_path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                                    file.content_matches = Some(matches);
                                    local_hits.push(file);
                                }
                                Ok(None) => {}
                                Err(ContentReadError::Cancelled) => break,
                                Err(err) if is_binary_skip_error(&err) => {
                                    skipped_binary.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(err) => record_error(&file.full_path, err.to_string()),
                            }
                        }
                        local_hits
                    })
                {
                    reader_handles.push(h);
                }
            }
        }
        drop(rx);

        if query.has_contents() && reader_handles.is_empty() {
            reader_failed = true;
        }
        let walk_threads = if request.search_subfolders {
            job.budget(crate::core::parallel::available_threads().clamp(2, 16))
        } else {
            1
        };
        #[cfg(target_os = "linux")]
        let index = if request.use_index && query.is_literal_content() {
            super::trigram::Index::open(&root, query.literal_content(), walk_threads)
        } else { None };
        // Each scanner owns a batch. Never hold a batch lock during a blocking send.
        let pending: Vec<_> = (0..walk_threads).map(|_| Mutex::new(Batch::default())).collect();
        let names: Vec<_> = (0..walk_threads).map(|_| Mutex::new(Vec::new())).collect();

        let send_batch = |mut batch: Vec<FileSearchMatch>| {
            // Fila limitada: os leitores de conteúdo aplicam contrapressão e a memória fica
            // constante mesmo com milhões de candidatos.
            while !cancel.is_cancelled() {
                match tx.send_timeout(batch, Duration::from_millis(25)) {
                    Ok(()) => break,
                    Err(crossbeam_channel::SendTimeoutError::Timeout(returned)) => batch = returned,
                    Err(crossbeam_channel::SendTimeoutError::Disconnected(_)) => break,
                }
            }
        };

        if !cancel.is_cancelled() && !reader_failed {
            crate::core::parallel::par_walk(
                &root,
                walk_threads,
                request.search_subfolders,
                &cancel,
                |we| {
                    use crate::core::parallel::WalkDecision;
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
                        #[cfg(target_os = "macos")]
                        if request.search_subfolders && !request.show_hidden && crate::platform::fs_ops::is_hidden_dir_entry(entry) {
                            return WalkDecision::Skip;
                        }
                        return WalkDecision::Descend;
                    }
                    if !ft.is_file() {
                        return WalkDecision::Skip;
                    }
                    examined.fetch_add(1, Ordering::Relaxed);
                    // Filtro de nome antes de `entry.metadata()` economiza `statx`.
                    if !query.matches_name(&name) {
                        return WalkDecision::Skip;
                    }
                    let entry_path = entry.path();
                    // Camada 1 do FindTextInFilesRust2: pula extensões binárias antes de `statx`/`open()`.
                    if query.has_contents() && is_skippable_binary_extension(&entry_path, request.search_documents)
                    {
                        skipped_binary.fetch_add(1, Ordering::Relaxed);
                        return WalkDecision::Skip;
                    }
                    let meta = match entry.metadata() {
                        Ok(m) => m,
                        Err(err) => {
                            record_error(&entry_path, err.to_string());
                            return WalkDecision::Skip;
                        }
                    };
                    #[cfg(target_os = "macos")]
                    if !request.show_hidden && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta)) {
                        return WalkDecision::Skip;
                    }
                    let modified = meta.modified().ok();
                    let created = meta.created().ok();
                    let accessed = meta.accessed().ok();
                    if !query.matches_dates(modified, created, accessed) {
                        return WalkDecision::Skip;
                    }
                    #[cfg(target_os = "linux")]
                    if let Some(idx) = &index && !is_document_path(&entry_path)
                        && !idx.possible(&entry_path, &meta, we.worker_id) {
                        return WalkDecision::Skip;
                    }
                    let candidate = FileSearchMatch {
                        full_path: entry_path,
                        // Most literal candidates never match. Materialize their
                        // display name only when a reader retains a result.
                        name: if query.has_contents() { String::new() } else { name.into_owned() },
                        created: created.and_then(|t| Timestamp::try_from(t).ok()),
                        modified: modified.and_then(|t| Timestamp::try_from(t).ok()),
                        length: meta.len(),
                        content_matches: None,
                    };
                    if !query.has_contents() {
                        let Some(previous) = claim_result(&found_count) else {
                            truncated.store(true, Ordering::Relaxed);
                            cancel.cancel();
                            return WalkDecision::Skip;
                        };
                        if progress_enabled
                            && previous % 128 == 0
                            && let Ok(mut cur) = current.try_lock()
                        {
                            *cur = candidate.full_path.to_string_lossy().into_owned();
                        }
                        names[we.worker_id].lock().unwrap().push(candidate);
                    } else {
                        // Feed idle readers early. Increase batching once the queue is busy.
                        let limit = if tx.len() < reader_handles.len() / 2 {
                            16
                        } else {
                            CANDIDATE_BATCH_FILES
                        };
                        let ready = pending[we.worker_id].lock().unwrap().push(candidate, limit);
                        if let Some(batch) = ready {
                            send_batch(batch);
                        }
                    }
                    WalkDecision::Skip
                },
                |path, err| record_error(path, err.to_string()),
            );
        }

        for shard in pending {
            let last = shard.into_inner().unwrap().files;
            if !last.is_empty() {
                send_batch(last);
            }
        }
        drop(tx);
        let mut shards = Vec::with_capacity(reader_handles.len());
        for h in reader_handles {
            match h.join() {
                Ok(hits) => shards.push(hits),
                Err(_) => reader_failed = true,
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(idx) = index && !cancel.is_cancelled() && !reader_failed {
            // A cache failure cannot invalidate the already verified search results.
            let _ = idx.save(&cancel);
        }
        if !query.has_contents() {
            shards.extend(names.into_iter().map(|shard| shard.into_inner().unwrap()));
        }
        let mut files = Vec::with_capacity(shards.iter().map(Vec::len).sum());
        for shard in shards {
            files.extend(shard);
        }

        {
            let (lock, cvar) = &*report_stop;
            let mut stopped = lock.lock().unwrap();
            *stopped = true;
            cvar.notify_all();
        }
        if let Some(Some(handle)) = report_thread {
            let _ = handle.join();
        }

        if reader_failed {
            return Err(SearchQueryError(
                t!("Falha nos leitores da pesquisa", "Search worker failure").to_owned(),
            ));
        }
        publish();

        let examples = std::mem::take(&mut *error_examples.lock().unwrap());
        Ok(FileSearchResult {
            files,
            examined_files: examined.load(Ordering::Relaxed),
            errors: errors.load(Ordering::Relaxed),
            skipped_binary: skipped_binary.load(Ordering::Relaxed),
            error_examples: examples,
            matching_lines: matching_lines.load(Ordering::Relaxed),
            elapsed: started.elapsed(),
            cancelled: cancel.is_cancelled() && !truncated.load(Ordering::Relaxed),
            truncated: truncated.load(Ordering::Relaxed),
        })
    }
}

/// Exporta resultados de pesquisa para arquivo texto (herdado do `FindTextInFilesRust2`):
/// `include_lines = true` escreve arquivo + linhas correspondentes numeradas;
/// `include_lines = false` escreve somente a lista de caminhos encontrados.
pub fn export_search_results(path: &Path, items: &[ExplorerItem], include_lines: bool) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    for item in items {
        writeln!(writer, "{}", item.full_path.display())?;
        if include_lines && let Some(ref summary) = item.content_matches {
            for line in &summary.lines {
                writeln!(
                    writer,
                    "{}",
                    tf!("\tLinha {}: {}", "\tLine {}: {}", line.line_number, line.text)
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
        #[cfg(target_os = "macos")]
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
        summary.push_str(&tf!(" · {} erro(s) de leitura", " · {} read error(s)", stats.errors));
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
