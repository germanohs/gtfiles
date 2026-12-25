//! Pesquisa de um texto literal no conteúdo de um arquivo, em blocos e sem carregá-lo inteiro.
mod lines;
mod prefilter;

use std::fs::File;
use std::io;
use std::path::Path;

use self::lines::PendingPreview;
use self::prefilter::{Prefiltered, file_changed_error};
use super::content_prefilter::RawPrefilter;
use super::content_reader::{ContentReadError, READ_BUFFER_SIZE, Source, with_encoding_fallback};
use crate::core::binary_filter::TextStats;
use crate::core::matcher::NeedleMatcher;
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    ContentEncoding, PREVIEW_CONTEXT, SearchQueryError, validate_literal,
};
use crate::platform::fs_ops::hint_sequential_read;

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
                hint_sequential_read(file);
                self.search_source(&mut Source::File(file), cancel)
            }
        }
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
