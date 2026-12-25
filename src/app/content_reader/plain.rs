//! Leitura de texto simples em blocos, compartilhada com o motor de busca literal.
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;

use super::{
    ContentReadError, MAX_TEXT_CHARACTERS, ResolvedEncoding, StrictStreamDecoder,
    TextContentBuffer, resolve_encoding,
};
use crate::core::binary_filter::TextStats;
use crate::core::models::ContentSearchSummary;
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{BlockSearch, CompiledSearchQuery, ContentEncoding};

pub(in crate::app) const READ_BUFFER_SIZE: usize = 64 * 1024;

/// Arquivo em disco, mapeamento sujeito a alterações ou buffer estável já lido pelo pré-filtro.
pub(in crate::app) enum Source<'a> {
    File(&'a mut File),
    Mapped(io::Cursor<&'a [u8]>),
    Mem {
        data: &'a [u8],
        pos: usize,
        prefiltered: Option<(ResolvedEncoding, usize)>,
    },
}

impl Source<'_> {
    pub(in crate::app) fn rewind(&mut self) -> io::Result<()> {
        match self {
            Source::File(file) => file.rewind(),
            Source::Mapped(data) => data.rewind(),
            Source::Mem { pos, .. } => {
                *pos = 0;
                Ok(())
            }
        }
    }

    /// Próximo bloco, vazio no fim. Do disco, lê até juntar `min` bytes ou o arquivo acabar.
    fn next<'b>(&'b mut self, buf: &'b mut [u8], min: usize) -> io::Result<&'b [u8]> {
        match self {
            Source::File(file) => {
                let mut count = 0usize;
                while count < min {
                    let n = file.read(&mut buf[count..])?;
                    if n == 0 {
                        break;
                    }
                    count += n;
                }
                Ok(&buf[..count])
            }
            // O arquivo pode mudar mesmo após validar o UTF-8. Só uma cópia estável vira str.
            Source::Mapped(data) => {
                let n = data.read(buf)?;
                Ok(&buf[..n])
            }
            Source::Mem { data, pos, .. } => {
                let end = (*pos + buf.len()).min(data.len());
                let block = &data[*pos..end];
                *pos = end;
                Ok(block)
            }
        }
    }

    /// A leitura integral e a pesquisa por linha usam a mesma detecção de
    /// codificação, validação dos blocos e verificação dos bytes finais.
    pub(in crate::app) fn visit_text(
        &mut self,
        encoding: ContentEncoding,
        force_latin1: bool,
        cancel: &CancelToken,
        buffer: &mut [u8],
        decoded: &mut String,
        mut consume: impl FnMut(&str) -> Result<(), ContentReadError>,
    ) -> Result<(), ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let prefiltered = match self {
            Source::Mem { prefiltered, .. } => *prefiltered,
            _ => None,
        };
        let first = self.next(buffer, 4096)?;
        let (encoding, skip) = if force_latin1 {
            (ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252), 0)
        } else if let Some(known) = prefiltered {
            known
        } else {
            resolve_encoding(first, encoding)?
        };
        let mut decoder = StrictStreamDecoder::new(encoding);
        let mut process = |block: &[u8], eof: bool| {
            if !eof && encoding == ResolvedEncoding::Utf8 && decoder.has_no_carry() {
                match simdutf8::compat::from_utf8(block) {
                    Ok(text) => return consume(text),
                    Err(err) if err.error_len().is_some() => {
                        return Err(ContentReadError::InvalidEncoding);
                    }
                    Err(_) => {} // Sequência dividida entre blocos.
                }
            }
            decoded.clear();
            decoder.decode_chunk(block, eof, decoded)?;
            if !decoded.is_empty() {
                consume(decoded)?;
            }
            Ok(())
        };

        process(&first[skip..], false)?;
        loop {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            let block = self.next(buffer, 1)?;
            if block.is_empty() {
                return process(&[], true);
            }
            process(block, false)?;
        }
    }
}

/// Se a primeira sequência inválida aparecer só depois da amostra, o modo
/// flexível tenta novamente em Windows-1252.
pub(in crate::app) fn with_encoding_fallback<T>(
    selection: ContentEncoding,
    mut read: impl FnMut(bool) -> Result<T, ContentReadError>,
) -> Result<T, ContentReadError> {
    match read(false) {
        Err(ContentReadError::InvalidEncoding)
            if selection == ContentEncoding::AutoUtf8OrLatin1 =>
        {
            read(true)
        }
        result => result,
    }
}

thread_local! {
    static BUFFERS: std::cell::RefCell<(Vec<u8>, String)> =
        std::cell::RefCell::new((vec![0; READ_BUFFER_SIZE], String::new()));
}

pub(super) fn read_plain_text(
    path: &Path,
    content_encoding: ContentEncoding,
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    BUFFERS.with_borrow_mut(|(buffer, decoded)| {
        with_encoding_fallback(content_encoding, |force_latin1| {
            let mut out = TextContentBuffer::new();
            let mut stats = TextStats::default();
            Source::File(&mut File::open(path)?).visit_text(
                content_encoding,
                force_latin1,
                cancel,
                buffer,
                decoded,
                |chunk| {
                    let chars = stats.observe(chunk).ok_or(ContentReadError::BinaryFile)?;
                    out.push_str_with_count(chunk, chars)
                },
            )?;
            if stats.is_binary() {
                return Err(ContentReadError::BinaryFile);
            }
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            Ok(out.into_string())
        })
    })
}

/// Booleana e regex em blocos que terminam em `\n`: a memória fica no bloco e na linha
/// corrente, não no arquivo. `spans_lines` pede o arquivo inteiro até o limite.
pub(in crate::app) fn search_plain_text(
    path: &Path,
    content_encoding: ContentEncoding,
    query: &CompiledSearchQuery,
    spans_lines: bool,
    cancel: &CancelToken,
) -> Result<Option<ContentSearchSummary>, ContentReadError> {
    // shortcut: acima de MAX_TEXT_CHARACTERS caracteres a regex multilinha vale por bloco e perde o
    // acerto que cruza a divisa, sobrepor blocos se aparecer caso real.
    let block = if spans_lines {
        MAX_TEXT_CHARACTERS
    } else {
        1 << 20
    };
    BUFFERS.with_borrow_mut(|(buffer, decoded)| {
        with_encoding_fallback(content_encoding, |force_latin1| {
            let mut search = BlockSearch::new(query);
            let mut stats = TextStats::default();
            let mut pending = String::new();
            let mut pending_chars = 0usize;
            let mut fed = false;
            Source::File(&mut File::open(path)?).visit_text(
                content_encoding,
                force_latin1,
                cancel,
                buffer,
                decoded,
                |chunk| {
                    // Caracteres, não bytes: Latin-1 dobra de tamanho em UTF-8 e o limite antigo
                    // (TextContentBuffer) contava caracteres.
                    pending_chars += stats.observe(chunk).ok_or(ContentReadError::BinaryFile)?;
                    pending.push_str(chunk);
                    if pending_chars < block {
                        return Ok(());
                    }
                    // Corta na última quebra do trecho novo: varrer o acumulado seria quadrático.
                    let cut = match memchr::memrchr(b'\n', chunk.as_bytes()) {
                        Some(i) => pending.len() - chunk.len() + i + 1,
                        // shortcut: linha sem `\n` acima de MAX_TEXT_CHARACTERS caracteres é
                        // cortada e perde o acerto sobre o corte, sobrepor blocos se aparecer caso real.
                        None if pending_chars >= MAX_TEXT_CHARACTERS => {
                            memchr::memrchr(b'\n', pending.as_bytes())
                                .map_or(pending.len(), |i| i + 1)
                        }
                        None => return Ok(()),
                    };
                    search.feed(&pending[..cut]);
                    pending.drain(..cut);
                    // O resto é a cauda após a última quebra: recontar sai barato.
                    pending_chars = pending.chars().count();
                    fed = true;
                    Ok(())
                },
            )?;
            if stats.is_binary() {
                return Err(ContentReadError::BinaryFile);
            }
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            if !fed {
                // Um bloco só: avaliação integral com curto-circuito, como na leitura completa.
                return Ok(query.preview_if_matched(&pending));
            }
            search.feed(&pending);
            Ok(search.finish())
        })
    })
}
