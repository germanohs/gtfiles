//! Uma pesquisa em andamento: a varredura das pastas e os leitores de conteúdo.
use crossbeam_channel::{Receiver, Sender, bounded};
use jiff::Timestamp;
use std::ffi::OsString;
use std::fs::DirEntry;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use super::FileSearchMatch;
use super::counters::SearchCounters;
use crate::app::content_reader::{
    ContentReadError, TextContentReader, is_binary_skip_error, is_document_path, search_plain_text,
};
use crate::app::find_text_worker::FindTextContentWorker;
use crate::app::regex_stream;
use crate::app::trigram;
use crate::core::binary_filter::is_skippable_binary_extension;
use crate::core::models::ContentSearchSummary;
use crate::core::operation_progress::CancelToken;
use crate::core::parallel::{WalkDecision, WalkEntry, walk_roots};
use crate::core::search_query::{
    CompiledSearchQuery, ContentSearchMode, SearchQueryError, SearchRequest,
};

/// Candidatos à leitura de conteúdo viajam em lotes da varredura para os leitores: um por um, cada
/// arquivo custava um acorda-e-dorme de thread na fila, mais caro que ler o próprio arquivo.
const CANDIDATE_BATCH_FILES: usize = 64;
/// Um lote fecha antes disso quando já soma este tanto de bytes, para que arquivos grandes não
/// fiquem em fila atrás de um único leitor.
const CANDIDATE_BATCH_BYTES: u64 = 1024 * 1024;
/// Lotes na fila: limita a memória (no máximo uns 2 mil candidatos à espera) e segura a varredura
/// quando os leitores não dão conta.
const CANDIDATE_QUEUE_BATCHES: usize = 32;

pub(super) type Candidates = Vec<FileSearchMatch>;

/// Fila dos leitores de conteúdo e quantos eles são.
type ReadQueue<'a> = (&'a Sender<Vec<ReadJob>>, usize);

/// A fila é limitada por quantidade e bytes. Em acertos durante a criação do índice,
/// o leitor recebe os próprios bytes já lidos pelo scanner.
struct ReadJob {
    file: FileSearchMatch,
    data: Option<Box<[u8]>>,
}

/// O que um leitor de pastas acumula.
#[derive(Default)]
struct Batch {
    unreported: u64,
    files: Candidates,
    queued: Vec<ReadJob>,
    bytes: u64,
    since: Option<Instant>,
    scratch: trigram::Scratch,
}

impl Batch {
    fn push(&mut self, candidate: ReadJob, limit: usize) -> Option<Vec<ReadJob>> {
        let age = self.since.get_or_insert_with(Instant::now).elapsed();
        self.bytes = self.bytes.saturating_add(candidate.file.length);
        self.queued.push(candidate);
        if self.queued.len() >= limit
            || self.bytes >= CANDIDATE_BATCH_BYTES
            || age >= Duration::from_millis(25)
        {
            self.bytes = 0;
            self.since = None;
            return Some(std::mem::take(&mut self.queued));
        }
        None
    }
}

/// Dados emprestados durante a busca. Os leitores terminam antes de devolver o resultado.
pub(super) struct SearchRun<'a> {
    pub(super) request: &'a SearchRequest,
    pub(super) query: &'a CompiledSearchQuery,
    pub(super) cancel: &'a CancelToken,
    pub(super) counters: &'a SearchCounters,
    pub(super) index: Option<&'a trigram::Index>,
}

impl SearchRun<'_> {
    /// `readers` só vale quando a pesquisa tem texto a procurar no conteúdo.
    pub(super) fn run(
        &self,
        root: PathBuf,
        scanners: usize,
        readers: usize,
    ) -> Result<Vec<Candidates>, SearchQueryError> {
        if self.query.has_contents() {
            self.search_contents(root, scanners, readers)
        } else {
            Ok(self.scan(root, scanners, None))
        }
    }

    fn search_contents(
        &self,
        root: PathBuf,
        scanners: usize,
        readers: usize,
    ) -> Result<Vec<Candidates>, SearchQueryError> {
        let request = self.request;
        let stream_regex = request.contents_mode == ContentSearchMode::RegularExpression
            && regex_stream::line_local(&request.contents_query, request.match_case);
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

    fn read_batches(&self, rx: Receiver<Vec<ReadJob>>, stream_regex: bool) -> Candidates {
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
            for ReadJob { mut file, data } in batch {
                if self.cancel.is_cancelled() {
                    return hits;
                }
                let result = self.read_file(
                    &file,
                    data.as_deref(),
                    query,
                    literal.as_mut(),
                    regex_buffer.as_mut(),
                );
                match result {
                    Ok(Some(mut summary)) => {
                        // A capacidade extra de cada prévia se acumula em buscas amplas.
                        summary.lines.shrink_to_fit();
                        self.counters.record_content_hit(summary.matching_lines);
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
        data: Option<&[u8]>,
        query: &CompiledSearchQuery,
        literal: Option<&mut FindTextContentWorker>,
        regex_buffer: Option<&mut Vec<u8>>,
    ) -> Result<Option<ContentSearchSummary>, ContentReadError> {
        let path = &file.full_path;
        let encoding = self.request.content_encoding;
        let read =
            || TextContentReader::read(path, self.request.search_documents, encoding, self.cancel);
        if let Some(worker) = literal {
            let summary = if let Some(bytes) = data {
                worker.search_bytes(bytes, self.cancel)?
            } else if is_document_path(path) {
                worker.search_text(&read()?, self.cancel)?
            } else {
                worker.search_file(path, self.cancel)?
            };
            return Ok((summary.matching_lines > 0).then_some(summary));
        }
        // Só regex que atravessa linhas (ou frase booleana com quebra) precisa do arquivo inteiro.
        let spans_lines = regex_buffer.is_none()
            && (self.request.contents_mode == ContentSearchMode::RegularExpression
                || self.request.contents_query.contains(['\r', '\n']));
        if let Some(buffer) = regex_buffer
            && file.length >= 1024 * 1024
            && !is_document_path(path)
            && let Some(summary) = regex_stream::scan(path, encoding, query, self.cancel, buffer)?
        {
            return Ok((summary.matching_lines > 0).then_some(summary));
        }
        if is_document_path(path) {
            return Ok(query.preview_if_matched(&read()?));
        }
        search_plain_text(path, encoding, query, spans_lines, self.cancel)
    }

    /// Sem filtro de conteúdo o próprio leitor da pasta acumula os resultados.
    /// Com filtro, ele envia lotes limitados para a fila dos leitores de conteúdo.
    fn scan(&self, root: PathBuf, threads: usize, queue: Option<ReadQueue<'_>>) -> Vec<Candidates> {
        let counters = self.counters;
        let batches = walk_roots(
            vec![root],
            threads,
            self.request.search_subfolders,
            self.cancel,
            |_| true,
            |entry, batch| self.visit(entry, batch, queue),
            |path, err| counters.errors.record(path, err),
        );
        let mut hits = Vec::new();
        for batch in batches {
            if let Some(idx) = self.index {
                let mut scratch = batch.scratch;
                idx.submit(&mut scratch);
            }
            counters
                .examined
                .fetch_add(batch.unreported, Ordering::Relaxed);
            if let Some((tx, _)) = queue
                && !batch.queued.is_empty()
            {
                let _ = tx.send(batch.queued);
            }
            if !batch.files.is_empty() {
                hits.push(batch.files);
            }
        }
        hits
    }

    fn visit(
        &self,
        entry: &WalkEntry<'_>,
        batch: &mut Batch,
        queue: Option<ReadQueue<'_>>,
    ) -> WalkDecision {
        let name = entry.entry.file_name();
        if !self.request.show_hidden && name.as_encoded_bytes().starts_with(b".") {
            return WalkDecision::Skip;
        }
        if entry.file_type.is_dir() && !entry.file_type.is_symlink() {
            return WalkDecision::Descend;
        }
        if entry.file_type.is_file()
            && let Some(candidate) = self.candidate(entry.entry, name, batch)
        {
            self.accept(candidate, batch, queue);
        }
        WalkDecision::Skip
    }

    /// Aplica os filtros a um arquivo, do mais barato ao que precisa abrir o arquivo.
    fn candidate(&self, entry: &DirEntry, name: OsString, batch: &mut Batch) -> Option<ReadJob> {
        let (request, counters, query) = (self.request, self.counters, self.query);
        // Um incremento global por grupo evita disputar o contador a cada nome.
        batch.unreported += 1;
        if batch.unreported == 64 {
            counters
                .examined
                .fetch_add(batch.unreported, Ordering::Relaxed);
            batch.unreported = 0;
        }
        let shown_name = name.to_string_lossy();
        // Filtro de nome antes de `entry.metadata()` economiza `statx`.
        if !query.matches_name(&shown_name) {
            return None;
        }
        let path = entry.path();
        // Camada 1 do FindTextInFilesRust2: pula extensões binárias antes de `statx`/`open()`.
        if query.has_contents() && is_skippable_binary_extension(&path, request.search_documents) {
            counters.skipped_binary.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(err) => {
                counters.errors.record(&path, err);
                return None;
            }
        };
        let modified = meta.modified().ok();
        let created = meta.created().ok();
        if !query.matches_dates(modified, created, meta.accessed().ok()) {
            return None;
        }
        let data = match self.index {
            Some(index) if !is_document_path(&path) => {
                match index.probe(&path, &meta, &mut batch.scratch) {
                    trigram::Probe::Skip => return None,
                    trigram::Probe::Read => None,
                    trigram::Probe::Buffered(bytes) => Some(bytes),
                }
            }
            _ => None,
        };
        Some(ReadJob {
            file: FileSearchMatch {
                full_path: path,
                // A maioria dos candidatos à leitura não tem o texto: o nome deles só é montado
                // quando um leitor guarda o resultado.
                name: if query.has_contents() {
                    String::new()
                } else {
                    name.into_string()
                        .unwrap_or_else(|s| s.to_string_lossy().into_owned())
                },
                created: created.and_then(|t| Timestamp::try_from(t).ok()),
                modified: modified.and_then(|t| Timestamp::try_from(t).ok()),
                length: meta.len(),
                content_matches: None,
            },
            data,
        })
    }

    fn accept(&self, candidate: ReadJob, batch: &mut Batch, queue: Option<ReadQueue<'_>>) {
        if let Some((tx, readers)) = queue {
            let limit = if tx.len() < readers / 2 {
                16
            } else {
                CANDIDATE_BATCH_FILES
            };
            if let Some(files) = batch.push(candidate, limit) {
                let _ = tx.send(files);
            }
        } else if self.counters.claim_without_content(self.cancel) {
            batch.files.push(candidate.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    use super::super::MAX_SEARCH_RESULTS;

    fn search_near_limit(
        contents_query: &str,
    ) -> (Vec<FileSearchMatch>, SearchCounters, CancelToken) {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..128 {
            fs::write(dir.path().join(format!("{i}.txt")), "encontrado").unwrap();
        }
        let request = SearchRequest {
            name_query: "*.txt".into(),
            contents_query: contents_query.into(),
            search_subfolders: true,
            ..Default::default()
        };
        let query = CompiledSearchQuery::compile(&request).unwrap();
        let counters = SearchCounters::default();
        counters
            .found
            .store(MAX_SEARCH_RESULTS as u64 - 1, Ordering::Relaxed);
        let cancel = CancelToken::new();
        let run = SearchRun {
            request: &request,
            query: &query,
            cancel: &cancel,
            counters: &counters,
            index: None,
        };
        let hits = run.run(dir.path().to_owned(), 4, 2).unwrap();
        (hits.into_iter().flatten().collect(), counters, cancel)
    }

    #[test]
    fn content_search_keeps_counting_and_returning_previews_past_the_name_limit() {
        let (hits, counters, cancel) = search_near_limit("encontrado");
        assert_eq!(hits.len(), 128);
        assert!(hits.iter().all(|file| {
            let summary = file.content_matches.as_ref().unwrap();
            summary.lines.len() == 1 && summary.lines[0].text == "encontrado"
        }));
        let progress = counters.snapshot(Instant::now());
        assert_eq!(progress.found_files, MAX_SEARCH_RESULTS - 1 + hits.len());
        assert_eq!(progress.examined_files, 128);
        assert_eq!(progress.matching_lines, 128);
        assert!(!counters.truncated.load(Ordering::Relaxed));
        assert!(!cancel.is_cancelled());
    }

    #[test]
    fn search_without_content_still_stops_at_the_name_limit() {
        let (hits, counters, cancel) = search_near_limit("");
        assert_eq!(hits.len(), 1);
        assert_eq!(counters.matching_lines.load(Ordering::Relaxed), 0);
        assert_eq!(
            counters.snapshot(Instant::now()).found_files,
            MAX_SEARCH_RESULTS
        );
        assert!(counters.truncated.load(Ordering::Relaxed));
        assert!(cancel.is_cancelled());
    }
}
