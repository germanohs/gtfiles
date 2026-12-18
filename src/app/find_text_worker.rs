use crate::app::content_prefilter::{RawPrefilter, RawScan};
use crate::app::content_reader::{
    ContentReadError, READ_BUFFER_SIZE, Source, binary_file_error, resolve_encoding,
    with_encoding_fallback,
};
use crate::core::binary_filter::count_disallowed_utf8_controls;
use crate::core::matcher::NeedleMatcher;
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    ContentEncoding, PREVIEW_CONTEXT, SearchQueryError, validate_literal,
};
use crate::platform::fs_ops::MappedFile;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub use crate::core::search_query::{MAX_PREVIEW_CHARACTERS, MAX_PREVIEW_LINES};
/// Arquivo que cabe aqui é lido com uma chamada só e pesquisado na memória.
const FILE_BUFFER_SIZE: usize = 256 * 1024;
/// A partir deste tamanho o pré-filtro varre o arquivo mapeado, onde o sistema permite. Abaixo
/// disso, criar e desfazer o mapeamento custa mais que copiar os bytes.
const MMAP_MIN_BYTES: u64 = 128 * 1024;

/// O que o pré-filtro concluiu sobre um arquivo aberto.
enum Prefiltered {
    /// O termo não está no arquivo.
    NoMatch,
    /// O arquivo inteiro está nos primeiros bytes do buffer; o motor decide lendo dali.
    InBuffer(usize),
    /// O motor decide lendo o arquivo do disco.
    Stream,
}

fn file_changed_error() -> ContentReadError {
    ContentReadError::Io(io::Error::other(t!(
        "O arquivo mudou de tamanho durante a pesquisa.",
        "The file changed size during the search."
    )))
}

/// Motor de streaming de conteúdo literal unificado (`FindTextInFiles2` + otimizações do `FindTextInFilesRust2`):
/// - Escaneamento SIMD em bloco inteiro antes de segmentar linhas (`memchr`/`memmem`/rarest-byte/Regex SIMD);
/// - Caminho zero-copy para UTF-8 válido em blocos de 64 KiB;
/// - Suporte completo a `whole_word`, UTF-8/16/32, BOM, XML e fallback `AutoUtf8OrLatin1`;
/// - Prévia limitada a 200 linhas e 512 caracteres com todas as ocorrências destacadas em bytes UTF-8 válidos.
pub struct FindTextContentWorker {
    matcher: NeedleMatcher,
    prefilter: Option<RawPrefilter>,
    selection: ContentEncoding,
    whole_word: bool,
    overlap_char_limit: usize,
    read_buffer: Vec<u8>,
    file_buffer: Vec<u8>,
    map_large_files: bool,
    decoded_chunk: String,
    window: String,
    window_chars: usize,
    overlap_chars: usize,
    preview: String,
    preview_chars: usize,
    preview_content_chars: usize,
    preview_start_chars: u64,
    lines: Vec<ContentMatchLine>,
    line_number: u64,
    line_chars: u64,
    matching_lines: u64,
    total_chars: u64,
    control_chars: u64,
    bytes_read: AtomicU64,
    matched: bool,
    skip_lf: bool,
    truncated: bool,
}

impl FindTextContentWorker {
    pub fn new(
        text: &str,
        match_case: bool,
        encoding: ContentEncoding,
    ) -> Result<Self, SearchQueryError> {
        Self::with_options(text, match_case, false, encoding)
    }

    pub fn with_options(
        text: &str,
        match_case: bool,
        whole_word: bool,
        encoding: ContentEncoding,
    ) -> Result<Self, SearchQueryError> {
        if text.is_empty() {
            return Err(SearchQueryError(
                t!(
                    "Informe um texto para a pesquisa literal de conteúdo.",
                    "Enter a text for the literal content search."
                )
                .to_string(),
            ));
        }
        validate_literal(text)?;
        let matcher = NeedleMatcher::new(text, match_case)?;
        Ok(Self::from_matcher(
            text, match_case, whole_word, encoding, matcher,
        ))
    }

    pub(crate) fn from_matcher(
        text: &str,
        match_case: bool,
        whole_word: bool,
        encoding: ContentEncoding,
        matcher: NeedleMatcher,
    ) -> Self {
        let needle_chars = text.chars().count();
        let overlap_min = if whole_word {
            needle_chars + 2
        } else {
            needle_chars.saturating_sub(1)
        };
        let overlap_char_limit = PREVIEW_CONTEXT.max(overlap_min);
        Self {
            matcher,
            prefilter: RawPrefilter::new(text, match_case),
            selection: encoding,
            whole_word,
            overlap_char_limit,
            read_buffer: vec![0u8; READ_BUFFER_SIZE],
            file_buffer: Vec::new(),
            map_large_files: true,
            decoded_chunk: String::with_capacity(READ_BUFFER_SIZE),
            window: String::with_capacity(READ_BUFFER_SIZE + overlap_char_limit * 4),
            window_chars: 0,
            overlap_chars: 0,
            preview: String::with_capacity(MAX_PREVIEW_CHARACTERS * 2),
            preview_chars: 0,
            preview_content_chars: 0,
            preview_start_chars: 0,
            lines: Vec::with_capacity(32),
            line_number: 1,
            line_chars: 0,
            matching_lines: 0,
            total_chars: 0,
            control_chars: 0,
            bytes_read: AtomicU64::new(0),
            matched: false,
            skip_lf: false,
            truncated: false,
        }
    }

    /// Desliga o mapeamento de arquivos grandes; o pré-filtro passa a ler em blocos, como já faz
    /// onde o sistema não mapeia. Existe para os testes cobrirem os dois caminhos.
    pub fn set_map_large_files(&mut self, on: bool) {
        self.map_large_files = on;
    }

    pub fn bytes_read(&self) -> u64 {
        self.bytes_read.load(Ordering::Relaxed)
    }

    pub fn search_file(
        &mut self,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let mut file = File::open(path)?;
        let mut whole = std::mem::take(&mut self.file_buffer);
        let res = self.search_open_file(&mut file, &mut whole, cancel);
        self.file_buffer = whole;
        res
    }

    fn search_open_file(
        &mut self,
        file: &mut File,
        whole: &mut Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        match self.prefilter_file(file, whole, cancel)? {
            Prefiltered::NoMatch => {
                self.reset();
                Ok(ContentSearchSummary {
                    matching_lines: 0,
                    lines: Vec::new(),
                    preview_truncated: false,
                })
            }
            Prefiltered::InBuffer(len) => {
                self.search_source(&mut Source::Mem { data: &whole[..len], pos: 0 }, cancel)
            }
            Prefiltered::Stream => {
                crate::platform::fs_ops::hint_sequential_read(file);
                self.search_source(&mut Source::File(file), cancel)
            }
        }
    }

    /// Decide, olhando só os bytes, se vale rodar o motor completo no arquivo.
    fn prefilter_file(
        &mut self,
        file: &mut File,
        whole: &mut Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<Prefiltered, ContentReadError> {
        let len = file.metadata()?.len();
        // Tamanho zero não diz nada: os arquivos de /proc informam zero e têm conteúdo.
        if len == 0 {
            return Ok(Prefiltered::Stream);
        }

        if len >= MMAP_MIN_BYTES
            && self.map_large_files
            && self.prefilter.is_some()
            && let Some(map) = MappedFile::map(file, len)
        {
            let data = map.bytes();
            // A detecção de codificação roda numa cópia: os bytes mapeados podem mudar.
            let sample_len = data.len().min(READ_BUFFER_SIZE);
            self.read_buffer[..sample_len].copy_from_slice(&data[..sample_len]);
            let outcome = match self.prefilter_for(&self.read_buffer[..sample_len]) {
                Ok(Some(pre)) => Ok(pre.scan(data, || !cancel.is_cancelled())),
                Ok(None) => Ok(RawScan::Hit),
                Err(err) => Err(err),
            };
            if map.faulted() {
                return Err(file_changed_error());
            }
            self.bytes_read.store(len, Ordering::Relaxed);
            return match outcome? {
                RawScan::Hit => Ok(Prefiltered::Stream),
                RawScan::Miss => Ok(Prefiltered::NoMatch),
                // Arquivo encolhido para o meio de uma página lê zeros no resto dela, sem SIGBUS.
                RawScan::Nul if file.metadata()?.len() != len => Err(file_changed_error()),
                RawScan::Nul => Err(binary_file_error()),
                RawScan::Stopped => Err(ContentReadError::Cancelled),
            };
        }

        if len > FILE_BUFFER_SIZE as u64 && self.prefilter.is_none() {
            return Ok(Prefiltered::Stream);
        }
        if whole.len() < FILE_BUFFER_SIZE {
            whole.resize(FILE_BUFFER_SIZE, 0);
        }
        let mut filled = 0usize;
        let mut total = 0u64;
        let mut first_round = true;
        let mut filter = None;
        loop {
            let mut eof = false;
            while filled < whole.len() {
                if cancel.is_cancelled() {
                    return Err(ContentReadError::Cancelled);
                }
                let n = file.read(&mut whole[filled..])?;
                if n == 0 {
                    eof = true;
                    break;
                }
                filled += n;
                total += n as u64;
                // O tamanho informado já chegou: dispensa a leitura extra que só confirmaria o fim.
                if total >= len {
                    eof = true;
                    break;
                }
            }
            self.bytes_read.store(total, Ordering::Relaxed);
            let whole_file = first_round && eof;
            if first_round {
                first_round = false;
                filter = self.prefilter_for(&whole[..filled.min(READ_BUFFER_SIZE)])?;
            }
            let hit = match filter {
                None => true,
                Some(pre) => match pre.scan(&whole[..filled], || !cancel.is_cancelled()) {
                    RawScan::Hit => true,
                    RawScan::Miss => false,
                    RawScan::Nul => return Err(binary_file_error()),
                    RawScan::Stopped => return Err(ContentReadError::Cancelled),
                },
            };
            if hit {
                return Ok(if whole_file {
                    Prefiltered::InBuffer(filled)
                } else {
                    Prefiltered::Stream
                });
            }
            if eof {
                return Ok(Prefiltered::NoMatch);
            }
            let keep = filter.map_or(0, RawPrefilter::overlap).min(filled);
            whole.copy_within(filled - keep..filled, 0);
            filled = keep;
        }
    }

    /// O pré-filtro, se ele vale para a codificação que a amostra indica.
    fn prefilter_for(&self, sample: &[u8]) -> Result<Option<&RawPrefilter>, ContentReadError> {
        let Some(pre) = self.prefilter.as_ref() else {
            return Ok(None);
        };
        // UTF-8 e Windows-1252 servem igualmente ao filtro, então a amostra não precisa ser
        // validada aqui para escolher entre as duas.
        let selection = if self.selection == ContentEncoding::AutoUtf8OrLatin1 {
            ContentEncoding::Automatic
        } else {
            self.selection
        };
        let (encoding, _) = resolve_encoding(sample, selection)?;
        Ok(RawPrefilter::applies_to(encoding).then_some(pre))
    }

    fn search_source(
        &mut self,
        source: &mut Source<'_>,
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        let mut buffer = std::mem::take(&mut self.read_buffer);
        let mut decoded = std::mem::take(&mut self.decoded_chunk);
        let result = with_encoding_fallback(self.selection, |force_latin1| {
            self.reset();
            source.rewind()?;
            source.visit_text(
                self.selection,
                force_latin1,
                cancel,
                &mut buffer,
                &mut decoded,
                |text, bytes| {
                    self.bytes_read.store(bytes, Ordering::Relaxed);
                    self.process_characters(text, cancel)
                },
            )?;
            self.finish(cancel)
        });
        self.read_buffer = buffer;
        self.decoded_chunk = decoded;
        result
    }

    pub fn search_text(
        &mut self,
        content: &str,
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        self.reset();
        let bytes = content.as_bytes();
        let mut offset = 0usize;
        while offset < bytes.len() {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            let mut end = (offset + READ_BUFFER_SIZE).min(bytes.len());
            while end < bytes.len() && !content.is_char_boundary(end) {
                end -= 1;
            }
            if end == offset {
                end = bytes.len();
            }
            self.process_characters(&content[offset..end], cancel)?;
            offset = end;
        }
        self.finish(cancel)
    }

    fn process_characters(
        &mut self,
        block: &str,
        cancel: &CancelToken,
    ) -> Result<(), ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if memchr::memchr(0, block.as_bytes()).is_some() {
            return Err(binary_file_error());
        }
        let (block_chars, block_ctrl) = count_disallowed_utf8_controls(block);
        self.total_chars += block_chars;
        self.control_chars += block_ctrl;

        // Abortagem precoce se controles não permitidos excederem 5% após >= 8 Ki chars.
        if self.total_chars >= 8192
            && self.control_chars >= 64
            && self.control_chars.saturating_mul(20) > self.total_chars
        {
            return Err(binary_file_error());
        }

        let mut slice = block;
        if self.skip_lf && !slice.is_empty() {
            self.skip_lf = false;
            slice = slice.strip_prefix('\n').unwrap_or(slice);
        }

        while !slice.is_empty() {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }

            // Sem uma linha pendente, procure o primeiro acerto no bloco inteiro.
            // Pule todas as linhas anteriores, mantendo a cauda se não houver acerto.
            let first_hit = if self.window.is_empty() && !self.matched {
                let bytes = slice.as_bytes();
                let Some((start, end)) =
                    self.matcher
                        .find_first_bounded(slice, self.whole_word, false)
                else {
                    if bytes.ends_with(b"\n") || bytes.ends_with(b"\r") {
                        self.line_number += count_line_breaks(bytes);
                        self.skip_lf = bytes.ends_with(b"\r");
                    } else if let Some(last) = memchr::memrchr2(b'\r', b'\n', bytes) {
                        self.line_number += count_line_breaks(&bytes[..=last]);
                        self.keep_nonmatching_tail(&slice[last + 1..]);
                    } else {
                        self.keep_nonmatching_tail(slice);
                    }
                    break;
                };
                let offset = memchr::memrchr2(b'\r', b'\n', &bytes[..start]).map_or(0, |i| i + 1);
                if offset != 0 {
                    self.line_number += count_line_breaks(&bytes[..offset]);
                    slice = &slice[offset..];
                }
                Some((start - offset, end - offset))
            } else {
                None
            };

            let bytes = slice.as_bytes();
            let Some(term) = memchr::memchr2(b'\r', b'\n', bytes) else {
                self.process_segment(slice);
                break;
            };
            if let Some((start, end)) = first_hit {
                self.record_complete_fast_line(&slice[..term], start, end);
            } else {
                self.process_segment(&slice[..term]);
                if !self.matched && self.whole_word && !self.window.is_empty() {
                    self.try_match_window(false);
                }
                self.complete_line();
            }

            slice = &slice[term + 1..];
            if bytes[term] == b'\r' {
                self.skip_lf = slice.is_empty();
                slice = slice.strip_prefix('\n').unwrap_or(slice);
            }
        }
        Ok(())
    }

    fn keep_nonmatching_tail(&mut self, tail: &str) {
        if tail.is_empty() {
            return;
        }
        let tail_chars = count_utf8_chars(tail);
        self.line_chars += tail_chars as u64;
        if tail_chars <= self.overlap_char_limit {
            self.window.push_str(tail);
            self.window_chars = tail_chars;
            self.overlap_chars = tail_chars;
        } else {
            let (kept, kept_chars) = char_tail_slice(tail, self.overlap_char_limit);
            self.window.push_str(kept);
            self.window_chars = kept_chars;
            self.overlap_chars = kept_chars;
        }
    }

    fn record_complete_fast_line(&mut self, line: &str, hit_start: usize, hit_end: usize) {
        self.matching_lines += 1;
        self.line_number += 1;
        if self.lines.len() >= MAX_PREVIEW_LINES {
            self.truncated = true;
            return;
        }
        // Bytes upper-bound the character count. Common short lines need
        // neither a character walk nor a temporary preview or second scan.
        if hit_start <= PREVIEW_CONTEXT && line.len() <= MAX_PREVIEW_CHARACTERS {
            let mut matches = vec![(hit_start, hit_end)];
            self.matcher.append_matches(line, self.whole_word, hit_end, &mut matches);
            self.lines.push(ContentMatchLine {
                line_number: self.line_number - 1,
                text: line.to_owned(),
                matches,
            });
            return;
        }
        let prefix = &line[..hit_start];
        let prefix_chars = count_utf8_chars(prefix);
        let skip_chars = prefix_chars.saturating_sub(PREVIEW_CONTEXT);
        let start_byte = if skip_chars > 0 {
            prefix
                .char_indices()
                .nth(skip_chars)
                .map_or(hit_start, |(idx, _)| idx)
        } else {
            0
        };
        let has_lead = skip_chars > 0;

        self.preview.clear();
        let lead_bytes = if has_lead {
            self.preview.push('…');
            '…'.len_utf8()
        } else {
            0
        };
        let rem_cap = MAX_PREVIEW_CHARACTERS.saturating_sub(usize::from(has_lead));
        let mut end_byte = line[start_byte..]
            .char_indices()
            .nth(rem_cap)
            .map_or(line.len(), |(rel, _)| start_byte + rel);
        let has_tail = end_byte < line.len();
        if has_tail {
            // Reserva 1 char para o '…' final mantendo limite total <= MAX_PREVIEW_CHARACTERS.
            let body_cap = rem_cap.saturating_sub(1);
            end_byte = line[start_byte..]
                .char_indices()
                .nth(body_cap)
                .map_or(line.len(), |(rel, _)| start_byte + rel);
        }
        self.preview.push_str(&line[start_byte..end_byte]);
        let body_end = self.preview.len();
        if has_tail {
            self.preview.push('…');
        }
        self.truncated |= has_lead || has_tail;

        let mut matches = self
            .matcher
            .find_all(&self.preview[lead_bytes..body_end], self.whole_word);
        for (s, e) in &mut matches {
            *s += lead_bytes;
            *e += lead_bytes;
        }
        self.lines.push(ContentMatchLine {
            line_number: self.line_number - 1,
            text: self.preview.clone(),
            matches,
        });
        self.preview.clear();
    }

    fn process_segment(&mut self, segment: &str) {
        if segment.is_empty() {
            return;
        }
        let seg_chars = count_utf8_chars(segment);
        if self.matched {
            if self.lines.len() < MAX_PREVIEW_LINES {
                self.append_preview(segment);
            }
            self.line_chars += seg_chars as u64;
            return;
        }

        self.window.push_str(segment);
        self.window_chars += seg_chars;

        if !self.try_match_window(self.whole_word) && self.window_chars > self.overlap_char_limit {
            let keep = self.overlap_char_limit;
            let drop_count = self.window_chars - keep;
            let keep_start_byte = self
                .window
                .char_indices()
                .nth(drop_count)
                .map_or(self.window.len(), |(idx, _)| idx);
            self.window.drain(..keep_start_byte);
            self.window_chars = keep;
            self.overlap_chars = keep;
        } else if !self.matched {
            self.overlap_chars = self.window_chars;
        }

        self.line_chars += seg_chars as u64;
    }

    fn try_match_window(&mut self, defer_unterminated_end: bool) -> bool {
        let Some((found_byte, _)) =
            self.matcher
                .find_first_bounded(&self.window, self.whole_word, defer_unterminated_end)
        else {
            return false;
        };

        self.matched = true;
        if self.lines.len() < MAX_PREVIEW_LINES {
            let prefix = &self.window[..found_byte];
            let mut start_byte = 0usize;
            let mut skipped_chars = 0usize;
            let prefix_chars = count_utf8_chars(prefix);
            if prefix_chars > PREVIEW_CONTEXT {
                let drop_count = prefix_chars - PREVIEW_CONTEXT;
                skipped_chars = drop_count;
                start_byte = prefix
                    .char_indices()
                    .nth(drop_count)
                    .map_or(found_byte, |(idx, _)| idx);
            }
            self.preview_start_chars =
                (self.line_chars.saturating_sub(self.overlap_chars as u64)) + skipped_chars as u64;
            if self.preview_start_chars > 0 {
                self.preview.push('…');
                self.preview_chars += 1;
            }
            let remaining_preview_cap = MAX_PREVIEW_CHARACTERS.saturating_sub(self.preview_chars);
            let mut added = 0usize;
            for ch in self.window[start_byte..].chars().take(remaining_preview_cap) {
                self.preview.push(ch);
                added += 1;
            }
            self.preview_chars += added;
            self.preview_content_chars += added;
        }
        self.window.clear();
        self.window_chars = 0;
        self.overlap_chars = 0;
        true
    }

    fn append_preview(&mut self, segment: &str) {
        let cap = MAX_PREVIEW_CHARACTERS.saturating_sub(self.preview_chars);
        if cap == 0 {
            return;
        }
        let mut added = 0usize;
        for ch in segment.chars().take(cap) {
            self.preview.push(ch);
            added += 1;
        }
        self.preview_chars += added;
        self.preview_content_chars += added;
    }

    fn complete_line(&mut self) {
        if self.matched {
            self.matching_lines += 1;
            if self.lines.len() < MAX_PREVIEW_LINES {
                let tail_cut =
                    self.preview_start_chars + (self.preview_content_chars as u64) < self.line_chars;
                if tail_cut {
                    if self.preview_chars >= MAX_PREVIEW_CHARACTERS {
                        self.preview.pop();
                        self.preview_chars -= 1;
                    }
                    self.preview.push('…');
                    self.preview_chars += 1;
                }
                self.truncated |= self.preview_start_chars > 0 || tail_cut;

                let lead_bytes = if self.preview_start_chars > 0 {
                    '…'.len_utf8()
                } else {
                    0
                };
                let body_end = if tail_cut {
                    self.preview.len().saturating_sub('…'.len_utf8())
                } else {
                    self.preview.len()
                };
                let mut matches = if body_end > lead_bytes {
                    self.matcher
                        .find_all(&self.preview[lead_bytes..body_end], self.whole_word)
                } else {
                    Vec::new()
                };
                for (s, e) in &mut matches {
                    *s += lead_bytes;
                    *e += lead_bytes;
                }

                self.lines.push(ContentMatchLine {
                    line_number: self.line_number,
                    text: self.preview.clone(),
                    matches,
                });
            } else {
                self.truncated = true;
            }
        }
        self.line_number += 1;
        self.reset_line();
    }

    fn reset_line(&mut self) {
        self.line_chars = 0;
        self.window.clear();
        self.window_chars = 0;
        self.overlap_chars = 0;
        self.preview.clear();
        self.preview_chars = 0;
        self.preview_content_chars = 0;
        self.preview_start_chars = 0;
        self.matched = false;
    }

    fn finish(&mut self, cancel: &CancelToken) -> Result<ContentSearchSummary, ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if self.control_chars > 0
            && self.control_chars.saturating_mul(100) > self.total_chars.max(1)
        {
            return Err(binary_file_error());
        }
        if self.whole_word && !self.matched && !self.window.is_empty() {
            self.try_match_window(false);
        }
        if self.line_chars > 0 || self.matched {
            self.complete_line();
        }
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        Ok(ContentSearchSummary {
            matching_lines: self.matching_lines,
            lines: std::mem::take(&mut self.lines),
            preview_truncated: self.truncated,
        })
    }

    fn reset(&mut self) {
        self.lines.clear();
        self.reset_line();
        self.line_number = 1;
        self.matching_lines = 0;
        self.total_chars = 0;
        self.control_chars = 0;
        self.bytes_read.store(0, Ordering::Relaxed);
        self.skip_lf = false;
        self.truncated = false;
    }
}

fn count_line_breaks(bytes: &[u8]) -> u64 {
    let mut count = 0u64;
    for pos in memchr::memchr2_iter(b'\r', b'\n', bytes) {
        if bytes[pos] == b'\r' && bytes.get(pos + 1) == Some(&b'\n') {
            continue;
        }
        count += 1;
    }
    count
}

fn count_utf8_chars(s: &str) -> usize {
    if s.is_ascii() {
        return s.len();
    }
    s.as_bytes()
        .iter()
        .filter(|&&b| (b & 0xC0) != 0x80)
        .count()
}

fn char_tail_slice(s: &str, keep_chars: usize) -> (&str, usize) {
    if keep_chars == 0 {
        return ("", 0);
    }
    if s.is_ascii() {
        if s.len() <= keep_chars {
            return (s, s.len());
        }
        return (&s[s.len() - keep_chars..], keep_chars);
    }
    let mut count = 0usize;
    for (idx, _) in s.char_indices().rev() {
        count += 1;
        if count == keep_chars {
            return (&s[idx..], keep_chars);
        }
    }
    (s, count)
}
