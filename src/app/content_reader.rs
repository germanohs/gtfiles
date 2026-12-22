//! Leitura de conteúdo para pesquisa em texto simples e em documentos.
mod documents;
mod encoding;
mod plain;

use crate::core::binary_filter::{DocumentKind, document_kind};
pub use crate::core::binary_filter::{
    is_document_path, is_excel_ext, is_legacy_office_ext, is_ooxml_ext, is_pdf_ext,
    is_powerpoint_ext, is_word_ext,
};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::ContentEncoding;
pub use encoding::{
    ResolvedEncoding, StrictStreamDecoder, detect_encoding, resolve_encoding, try_detect_bom,
};
pub(super) use plain::{READ_BUFFER_SIZE, Source, search_plain_text, with_encoding_fallback};
use std::io;
use std::path::Path;
use thiserror::Error;

pub const MAX_TEXT_CHARACTERS: usize = 32_000_000;

#[derive(Debug, Error)]
pub enum ContentReadError {
    #[error("{}", t!("Operação cancelada.", "Operation canceled."))]
    Cancelled,
    #[error("{}", t!("O arquivo contém dados binários e não pode ser pesquisado como texto simples.", "The file contains binary data and cannot be searched as plain text."))]
    BinaryFile,
    #[error("{}", t!("O arquivo é binário ou contém bytes inválidos para a codificação selecionada. Verifique a opção de codificação do conteúdo.", "The file is binary or contains invalid bytes for the selected encoding. Check the content encoding option."))]
    InvalidEncoding,
    #[error("{0}")]
    NotSupported(String),
    #[error("{0}")]
    InvalidData(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// A contagem de ignorados é independente do idioma da mensagem.
pub fn is_binary_skip_error(err: &ContentReadError) -> bool {
    matches!(
        err,
        ContentReadError::BinaryFile | ContentReadError::InvalidEncoding
    )
}

pub struct TextContentReader;

impl TextContentReader {
    pub fn read(
        path: &Path,
        search_documents: bool,
        content_encoding: ContentEncoding,
        cancel: &CancelToken,
    ) -> Result<String, ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        match document_kind(ext) {
            None => plain::read_plain_text(path, content_encoding, cancel),
            Some(_) if !search_documents => Err(ContentReadError::NotSupported(
                t!(
                    "Ative a pesquisa Office/PDF para pesquisar o conteúdo deste documento.",
                    "Enable Office/PDF search to search the content of this document."
                )
                .to_string(),
            )),
            Some(DocumentKind::Pdf) => documents::read_pdf(path, cancel),
            Some(DocumentKind::LegacyOffice) => Err(ContentReadError::NotSupported(tf!(
                "A pesquisa de conteúdo em .{ext} (formato Office legado) requer conversão externa não disponível nativamente no Linux. Converta para .docx/.xlsx/.pptx ou PDF.",
                "Content search in .{ext} (legacy Office format) requires an external conversion that is not natively available on Linux. Convert to .docx/.xlsx/.pptx or PDF."
            ))),
            Some(kind) => documents::read_office_xml(path, kind, cancel),
        }
    }
}

struct TextContentBuffer {
    buf: String,
    chars: usize,
}

impl TextContentBuffer {
    fn new() -> Self {
        Self {
            buf: String::new(),
            chars: 0,
        }
    }

    fn push_char(&mut self, c: char) -> Result<(), ContentReadError> {
        if self.chars + 1 > MAX_TEXT_CHARACTERS {
            return Err(Self::size_limit());
        }
        self.buf.push(c);
        self.chars += 1;
        Ok(())
    }

    fn push_str(&mut self, s: &str) -> Result<(), ContentReadError> {
        self.push_str_with_count(s, s.chars().count())
    }

    fn push_str_with_count(&mut self, s: &str, count: usize) -> Result<(), ContentReadError> {
        if self.chars + count > MAX_TEXT_CHARACTERS {
            return Err(Self::size_limit());
        }
        self.buf.push_str(s);
        self.chars += count;
        Ok(())
    }

    fn size_limit() -> ContentReadError {
        ContentReadError::InvalidData(
            t!("O texto extraído excede o limite de 32 milhões de caracteres por arquivo (aproximadamente 64 MiB).", "The extracted text exceeds the limit of 32 million characters per file (about 64 MiB).")
                .to_string(),
        )
    }

    fn into_string(self) -> String {
        self.buf
    }
}
