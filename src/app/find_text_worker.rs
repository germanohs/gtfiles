use crate::app::content_prefilter::{RawPrefilter, RawScan};
use crate::app::content_reader::{
    ContentReadError, READ_BUFFER_SIZE, ResolvedEncoding, Source, resolve_encoding,
    with_encoding_fallback,
};
use crate::core::binary_filter::TextStats;
use crate::core::matcher::NeedleMatcher;
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    ContentEncoding, PREVIEW_CONTEXT, SearchQueryError, count_line_breaks, preview_line,
    preview_range, suffix_start, validate_literal,
};
use crate::platform::fs_ops::MappedFile;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub use crate::core::search_query::{MAX_PREVIEW_CHARACTERS, MAX_PREVIEW_LINES};
/// Arquivo que cabe aqui é lido com uma chamada só e pesquisado na memória.
const FILE_BUFFER_SIZE: usize = 256 * 1024;
/// A partir deste tamanho o pré-filtro varre o arquivo mapeado, onde o sistema permite. Abaixo
/// disso, criar e desfazer o mapeamento custa mais que copiar os bytes.
const MMAP_MIN_BYTES: u64 = 128 * 1024;

#[derive(Clone, Copy)]
struct ByteFilter<'a> {
    filter: &'a RawPrefilter,
    encoding: (ResolvedEncoding, usize),
}

/// O que o pré-filtro concluiu sobre um arquivo aberto.
enum Prefiltered {
    /// O termo não está no arquivo.
    NoMatch,
    /// O arquivo inteiro está nos primeiros bytes do buffer; o motor decide lendo dali.
    InBuffer(usize, Option<(ResolvedEncoding, usize)>),
    /// Continua usando o mapeamento em blocos, sem reler o arquivo via read.
    Mapped(MappedFile),
    /// O motor decide lendo o arquivo do disco.
    Stream,
}

fn file_changed_error() -> ContentReadError {
    ContentReadError::Io(io::Error::other(t!(
        "O arquivo mudou de tamanho durante a pesquisa.",
        "The file changed size during the search."
    )))
}

/// Corpo de uma prévia cuja linha atravessa blocos. O limite inclui as reticências.
#[derive(Default)]
struct PendingPreview {
    body: String,
    chars: usize,
    leading: bool,
    trailing: bool,
}

impl PendingPreview {
    fn append(&mut self, segment: &str) {
        if self.trailing {
            return;
        }
        let capacity = MAX_PREVIEW_CHARACTERS - self.chars - usize::from(self.leading);
        let mut chars = segment.chars();
        for ch in chars.by_ref().take(capacity) {
            self.body.push(ch);
            self.chars += 1;
        }
        if chars.next().is_some() {
            self.body.pop();
            self.trailing = true;
        }
    }

    fn clear(&mut self) {
        self.body.clear();
        self.chars = 0;
        self.leading = false;
        self.trailing = false;
    }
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
    preview: PendingPreview,
    lines: Vec<ContentMatchLine>,
    line_number: u64,
    matching_lines: u64,
    stats: TextStats,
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
            preview: PendingPreview::default(),
            lines: Vec::with_capacity(32),
            line_number: 1,
            matching_lines: 0,
            stats: TextStats::default(),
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

    pub(super) fn search_bytes(
        &mut self,
        data: &[u8],
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        self.search_source(
            &mut Source::Mem {
                data,
                pos: 0,
                prefiltered: None,
            },
            cancel,
        )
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
            Prefiltered::InBuffer(len, prefiltered) => self.search_source(
                &mut Source::Mem {
                    data: &whole[..len],
                    pos: 0,
                    prefiltered,
                },
                cancel,
            ),
            Prefiltered::Mapped(map) => {
                let mut source = Source::Mapped(io::Cursor::new(map.bytes()));
                let result = self.search_source(&mut source, cancel);
                if map.faulted() || file.metadata()?.len() != map.bytes().len() as u64 {
                    return Err(file_changed_error());
                }
                result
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
                Ok(Some(pre)) => Ok(pre.filter.scan(data, || !cancel.is_cancelled())),
                Ok(None) => Ok(RawScan::Hit),
                Err(err) => Err(err),
            };
            if map.faulted() {
                return Err(file_changed_error());
            }
            return match outcome? {
                RawScan::Hit => Ok(Prefiltered::Mapped(map)),
                RawScan::Miss => Ok(Prefiltered::NoMatch),
                // Arquivo encolhido para o meio de uma página lê zeros no resto dela, sem SIGBUS.
                RawScan::Nul if file.metadata()?.len() != len => Err(file_changed_error()),
                RawScan::Nul => Err(ContentReadError::BinaryFile),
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
            let whole_file = first_round && eof;
            if first_round {
                first_round = false;
                filter = self.prefilter_for(&whole[..filled.min(READ_BUFFER_SIZE)])?;
            }
            let hit = match filter {
                None => true,
                Some(pre) => match pre.filter.scan(&whole[..filled], || !cancel.is_cancelled()) {
                    RawScan::Hit => true,
                    RawScan::Miss => false,
                    RawScan::Nul => return Err(ContentReadError::BinaryFile),
                    RawScan::Stopped => return Err(ContentReadError::Cancelled),
                },
            };
            if hit {
                return Ok(if whole_file {
                    Prefiltered::InBuffer(filled, filter.map(|pre| pre.encoding))
                } else {
                    Prefiltered::Stream
                });
            }
            if eof {
                return Ok(Prefiltered::NoMatch);
            }
            let keep = filter.map_or(0, |pre| pre.filter.overlap()).min(filled);
            whole.copy_within(filled - keep..filled, 0);
            filled = keep;
        }
    }

    /// O pré-filtro, se ele vale para a codificação que a amostra indica.
    fn prefilter_for(&self, sample: &[u8]) -> Result<Option<ByteFilter<'_>>, ContentReadError> {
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
        let encoding = resolve_encoding(sample, selection)?;
        Ok(RawPrefilter::applies_to(encoding.0).then_some(ByteFilter {
            filter: pre,
            encoding,
        }))
    }

    fn search_source(
        &mut self,
        source: &mut Source<'_>,
        cancel: &CancelToken,
    ) -> Result<ContentSearchSummary, ContentReadError> {
        // O pré-filtro só garante a ausência de NUL no buffer completo e imutável.
        let checked_nul = matches!(
            source,
            Source::Mem {
                prefiltered: Some(_),
                ..
            }
        );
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
                |text| self.process_characters(text, checked_nul, cancel),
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
            self.process_characters(&content[offset..end], false, cancel)?;
            offset = end;
        }
        self.finish(cancel)
    }

    fn process_characters(
        &mut self,
        block: &str,
        checked_nul: bool,
        cancel: &CancelToken,
    ) -> Result<(), ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if checked_nul {
            self.stats.observe_without_nul(block);
        } else {
            self.stats
                .observe(block)
                .ok_or(ContentReadError::BinaryFile)?;
        }
        if self.stats.clearly_binary() {
            return Err(ContentReadError::BinaryFile);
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
                        .find_first_bounded(slice, 0, self.whole_word, false)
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
        let start = suffix_start(tail, self.overlap_char_limit);
        self.preview.leading = start > 0;
        self.window.push_str(&tail[start..]);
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
            self.matcher
                .append_matches(line, self.whole_word, hit_end, &mut matches);
            self.lines.push(ContentMatchLine {
                line_number: self.line_number - 1,
                text: line.to_owned(),
                matches,
            });
            return;
        }
        let range = preview_range(line, hit_start);
        let body = &line[range.clone()];
        let (lead, tail) = (range.start != 0, range.end < line.len());
        self.truncated |= lead || tail;
        let matches = self.matcher.find_all(body, self.whole_word);
        self.lines.push(preview_line(
            self.line_number - 1,
            body,
            lead,
            tail,
            matches,
        ));
    }

    fn process_segment(&mut self, segment: &str) {
        if segment.is_empty() {
            return;
        }
        if self.matched {
            if self.lines.len() < MAX_PREVIEW_LINES {
                self.preview.append(segment);
            }
            return;
        }
        self.window.push_str(segment);
        if !self.try_match_window(self.whole_word) {
            let start = suffix_start(&self.window, self.overlap_char_limit);
            if start != 0 {
                self.window.drain(..start);
                self.preview.leading = true;
            }
        }
    }

    fn try_match_window(&mut self, defer_unterminated_end: bool) -> bool {
        // Um recorte não cria uma fronteira de palavra. Há pelo menos dois
        // caracteres de contexto além do termo, então o início já foi testado.
        let from = if self.whole_word && self.preview.leading {
            self.window.chars().next().map_or(0, char::len_utf8)
        } else {
            0
        };
        let Some((found_byte, _)) = self.matcher.find_first_bounded(
            &self.window,
            from,
            self.whole_word,
            defer_unterminated_end,
        ) else {
            return false;
        };

        self.matched = true;
        if self.lines.len() < MAX_PREVIEW_LINES {
            let start = suffix_start(&self.window[..found_byte], PREVIEW_CONTEXT);
            self.preview.leading |= start > 0;
            self.preview.append(&self.window[start..]);
        }
        self.window.clear();
        true
    }

    fn complete_line(&mut self) {
        if self.matched {
            self.matching_lines += 1;
            if self.lines.len() < MAX_PREVIEW_LINES {
                let preview = &self.preview;
                self.truncated |= preview.leading || preview.trailing;
                let matches = self.matcher.find_all(&preview.body, self.whole_word);
                self.lines.push(preview_line(
                    self.line_number,
                    &preview.body,
                    preview.leading,
                    preview.trailing,
                    matches,
                ));
            } else {
                self.truncated = true;
            }
        }
        self.line_number += 1;
        self.reset_line();
    }

    fn reset_line(&mut self) {
        self.window.clear();
        self.preview.clear();
        self.matched = false;
    }

    fn finish(&mut self, cancel: &CancelToken) -> Result<ContentSearchSummary, ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if self.stats.is_binary() {
            return Err(ContentReadError::BinaryFile);
        }
        if self.whole_word && !self.matched && !self.window.is_empty() {
            self.try_match_window(false);
        }
        if self.matched {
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
        self.stats = TextStats::default();
        self.skip_lf = false;
        self.truncated = false;
    }
}
