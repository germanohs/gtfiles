pub use crate::core::binary_filter::{
    is_document_path, is_excel_ext, is_legacy_office_ext, is_ooxml_ext, is_pdf_ext,
    is_powerpoint_ext, is_word_ext,
};
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::ContentEncoding;
use encoding_rs::Encoding;
use flate2::bufread::DeflateDecoder;
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesRef, Event};
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use rawzip::{CompressionMethod, FileReader, ZipArchive, ZipArchiveEntryWayfinder, ZipReader, ZipVerifier};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use thiserror::Error;

pub const MAX_TEXT_CHARACTERS: usize = 32_000_000;
const MAX_XML_BYTES: u64 = (MAX_TEXT_CHARACTERS as u64) * 8;

const WORD_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WORD_NS_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const DRAWING_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DRAWING_NS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const SHEET_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const SHEET_NS_STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

#[derive(Debug, Error)]
pub enum ContentReadError {
    #[error("{}", t!("Operação cancelada.", "Operation canceled."))]
    Cancelled,
    #[error("{0}")]
    NotSupported(String),
    #[error("{0}")]
    InvalidData(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Utf32Le,
    Utf32Be,
    Iso88591,
    Ibm850,
    EncodingRs(&'static Encoding),
}

/// Tabela oficial IBM850 (CP850 / OEM DOS) para os bytes 0x80..=0xFF.
const IBM850_HIGH: [char; 128] = [
    // 0x80..=0x87
    '\u{00C7}', '\u{00FC}', '\u{00E9}', '\u{00E2}', '\u{00E4}', '\u{00E0}', '\u{00E5}', '\u{00E7}',
    // 0x88..=0x8F
    '\u{00EA}', '\u{00EB}', '\u{00E8}', '\u{00EF}', '\u{00EE}', '\u{00EC}', '\u{00C4}', '\u{00C5}',
    // 0x90..=0x97
    '\u{00C9}', '\u{00E6}', '\u{00C6}', '\u{00F4}', '\u{00F6}', '\u{00F2}', '\u{00FB}', '\u{00F9}',
    // 0x98..=0x9F
    '\u{00FF}', '\u{00D6}', '\u{00DC}', '\u{00F8}', '\u{00A3}', '\u{00D8}', '\u{00D7}', '\u{0192}',
    // 0xA0..=0xA7
    '\u{00E1}', '\u{00ED}', '\u{00F3}', '\u{00FA}', '\u{00F1}', '\u{00D1}', '\u{00AA}', '\u{00BA}',
    // 0xA8..=0xAF
    '\u{00BF}', '\u{00AE}', '\u{00AC}', '\u{00BD}', '\u{00BC}', '\u{00A1}', '\u{00AB}', '\u{00BB}',
    // 0xB0..=0xB7
    '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}', '\u{00C1}', '\u{00C2}', '\u{00C0}',
    // 0xB8..=0xBF
    '\u{00A9}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255D}', '\u{00A2}', '\u{00A5}', '\u{2510}',
    // 0xC0..=0xC7
    '\u{2514}', '\u{2534}', '\u{252C}', '\u{251C}', '\u{2500}', '\u{253C}', '\u{00E3}', '\u{00C3}',
    // 0xC8..=0xCF
    '\u{255A}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}', '\u{2550}', '\u{256C}', '\u{00A4}',
    // 0xD0..=0xD7
    '\u{00F0}', '\u{00D0}', '\u{00CA}', '\u{00CB}', '\u{00C8}', '\u{0131}', '\u{00CD}', '\u{00CE}',
    // 0xD8..=0xDF
    '\u{00CF}', '\u{2518}', '\u{250C}', '\u{2588}', '\u{2584}', '\u{00A6}', '\u{00CC}', '\u{2580}',
    // 0xE0..=0xE7
    '\u{00D3}', '\u{00DF}', '\u{00D4}', '\u{00D2}', '\u{00F5}', '\u{00D5}', '\u{00B5}', '\u{00FE}',
    // 0xE8..=0xEF
    '\u{00DE}', '\u{00DA}', '\u{00DB}', '\u{00D9}', '\u{00FD}', '\u{00DD}', '\u{00AF}', '\u{00B4}',
    // 0xF0..=0xF7
    '\u{00AD}', '\u{00B1}', '\u{2017}', '\u{00BE}', '\u{00B6}', '\u{00A7}', '\u{00F7}', '\u{00B8}',
    // 0xF8..=0xFF
    '\u{00B0}', '\u{00A8}', '\u{00B7}', '\u{00B9}', '\u{00B3}', '\u{00B2}', '\u{25A0}', '\u{00A0}',
];

/// Stateful strict streaming byte decoder (rejects malformed/truncated bytes without silent U+FFFD replacement).
pub struct StrictStreamDecoder {
    encoding: ResolvedEncoding,
    carry: [u8; 4],
    carry_len: usize,
    rs_decoder: Option<encoding_rs::Decoder>,
}

impl StrictStreamDecoder {
    pub fn new(encoding: ResolvedEncoding) -> Self {
        let rs_decoder = match encoding {
            ResolvedEncoding::EncodingRs(enc) => Some(enc.new_decoder_without_bom_handling()),
            _ => None,
        };
        Self {
            encoding,
            carry: [0; 4],
            carry_len: 0,
            rs_decoder,
        }
    }

    pub fn has_no_carry(&self) -> bool {
        self.carry_len == 0
    }

    /// Decodes `input` into `out` (appending). When `eof == true`, any incomplete trailing sequence is an error.
    pub fn decode_chunk(
        &mut self,
        input: &[u8],
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        match self.encoding {
            ResolvedEncoding::Utf8 => self.decode_utf8(input, eof, out),
            ResolvedEncoding::Utf16Le => self.decode_utf16(input, true, eof, out),
            ResolvedEncoding::Utf16Be => self.decode_utf16(input, false, eof, out),
            ResolvedEncoding::Utf32Le => self.decode_utf32(input, true, eof, out),
            ResolvedEncoding::Utf32Be => self.decode_utf32(input, false, eof, out),
            ResolvedEncoding::Iso88591 => {
                out.reserve(input.len());
                for &b in input {
                    out.push(char::from(b));
                }
                Ok(())
            }
            ResolvedEncoding::Ibm850 => {
                out.reserve(input.len());
                for &b in input {
                    if b < 0x80 {
                        out.push(char::from(b));
                    } else {
                        out.push(IBM850_HIGH[(b - 0x80) as usize]);
                    }
                }
                Ok(())
            }
            ResolvedEncoding::EncodingRs(_) => self.decode_encoding_rs(input, eof, out),
        }
    }

    fn decode_utf8(
        &mut self,
        mut input: &[u8],
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        if self.carry_len > 0 {
            let need = (4 - self.carry_len).min(input.len());
            self.carry[self.carry_len..self.carry_len + need].copy_from_slice(&input[..need]);
            let combined_len = self.carry_len + need;
            match std::str::from_utf8(&self.carry[..combined_len]) {
                Ok(s) => {
                    out.push_str(s);
                    input = &input[need..];
                    self.carry_len = 0;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0 {
                        // Safety: valid_up_to guarantees valid UTF-8 prefix.
                        let s = unsafe { std::str::from_utf8_unchecked(&self.carry[..valid]) };
                        out.push_str(s);
                        let consumed_from_input = valid.saturating_sub(self.carry_len);
                        let remaining_in_carry = self.carry_len.saturating_sub(valid);
                        if remaining_in_carry > 0 {
                            self.carry.copy_within(valid..self.carry_len, 0);
                            self.carry_len = remaining_in_carry;
                            // Retry with same input slice now that valid prefix was consumed.
                            return self.decode_utf8(input, eof, out);
                        }
                        self.carry_len = 0;
                        input = &input[consumed_from_input..];
                    } else if err.error_len().is_some() {
                        return Err(invalid_encoding_error());
                    } else {
                        // Still incomplete sequence.
                        self.carry_len = combined_len;
                        if eof && self.carry_len > 0 {
                            return Err(invalid_encoding_error());
                        }
                        return Ok(());
                    }
                }
            }
        }

        if !input.is_empty() {
            match simdutf8::compat::from_utf8(input) {
                Ok(s) => {
                    out.push_str(s);
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0 {
                        let s = unsafe { std::str::from_utf8_unchecked(&input[..valid]) };
                        out.push_str(s);
                    }
                    if err.error_len().is_some() {
                        return Err(invalid_encoding_error());
                    }
                    // Incomplete UTF-8 sequence at end of chunk (1..=3 bytes).
                    let tail = &input[valid..];
                    if eof {
                        return Err(invalid_encoding_error());
                    }
                    self.carry[..tail.len()].copy_from_slice(tail);
                    self.carry_len = tail.len();
                }
            }
        }

        if eof && self.carry_len > 0 {
            return Err(invalid_encoding_error());
        }
        Ok(())
    }

    fn decode_utf16(
        &mut self,
        input: &[u8],
        le: bool,
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        // Carry can hold 1 stray byte OR 2 bytes (high surrogate) OR 3 bytes (high surrogate + 1 byte).
        let mut combined = Vec::with_capacity(self.carry_len + input.len());
        combined.extend_from_slice(&self.carry[..self.carry_len]);
        combined.extend_from_slice(input);
        self.carry_len = 0;

        let mut pos = 0usize;
        while pos + 2 <= combined.len() {
            let unit = if le {
                u16::from_le_bytes([combined[pos], combined[pos + 1]])
            } else {
                u16::from_be_bytes([combined[pos], combined[pos + 1]])
            };
            if (0xD800..=0xDBFF).contains(&unit) {
                if pos + 4 > combined.len() {
                    break;
                }
                let low = if le {
                    u16::from_le_bytes([combined[pos + 2], combined[pos + 3]])
                } else {
                    u16::from_be_bytes([combined[pos + 2], combined[pos + 3]])
                };
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return Err(invalid_encoding_error());
                }
                let cp = 0x10000 + (((unit as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                let ch = char::from_u32(cp).ok_or_else(invalid_encoding_error)?;
                out.push(ch);
                pos += 4;
            } else if (0xDC00..=0xDFFF).contains(&unit) {
                return Err(invalid_encoding_error());
            } else {
                let ch = char::from_u32(unit as u32).ok_or_else(invalid_encoding_error)?;
                out.push(ch);
                pos += 2;
            }
        }

        let rem = &combined[pos..];
        if !rem.is_empty() {
            if eof {
                return Err(invalid_encoding_error());
            }
            debug_assert!(rem.len() <= 3);
            self.carry[..rem.len()].copy_from_slice(rem);
            self.carry_len = rem.len();
        }
        Ok(())
    }

    fn decode_utf32(
        &mut self,
        input: &[u8],
        le: bool,
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        let mut combined = Vec::with_capacity(self.carry_len + input.len());
        combined.extend_from_slice(&self.carry[..self.carry_len]);
        combined.extend_from_slice(input);
        self.carry_len = 0;

        let mut pos = 0usize;
        while pos + 4 <= combined.len() {
            let bytes = [
                combined[pos],
                combined[pos + 1],
                combined[pos + 2],
                combined[pos + 3],
            ];
            let cp = if le {
                u32::from_le_bytes(bytes)
            } else {
                u32::from_be_bytes(bytes)
            };
            let ch = char::from_u32(cp).ok_or_else(invalid_encoding_error)?;
            out.push(ch);
            pos += 4;
        }
        let rem = &combined[pos..];
        if !rem.is_empty() {
            if eof {
                return Err(invalid_encoding_error());
            }
            self.carry[..rem.len()].copy_from_slice(rem);
            self.carry_len = rem.len();
        }
        Ok(())
    }

    fn decode_encoding_rs(
        &mut self,
        mut input: &[u8],
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        let dec = self.rs_decoder.as_mut().unwrap();
        let mut buf = [0u8; 8192];
        loop {
            let (result, read, written) =
                dec.decode_to_str_without_replacement(input, std::str::from_utf8_mut(&mut buf).unwrap(), eof);
            out.push_str(std::str::from_utf8(&buf[..written]).unwrap());
            input = &input[read..];
            match result {
                encoding_rs::DecoderResult::InputEmpty => break,
                encoding_rs::DecoderResult::OutputFull => continue,
                encoding_rs::DecoderResult::Malformed(_, _) => {
                    return Err(invalid_encoding_error());
                }
            }
        }
        Ok(())
    }
}

pub fn invalid_encoding_error() -> ContentReadError {
    ContentReadError::NotSupported(
        t!("O arquivo é binário ou contém bytes inválidos para a codificação selecionada. Verifique a opção de codificação do conteúdo.", "The file is binary or contains invalid bytes for the selected encoding. Check the content encoding option.")
            .to_string(),
    )
}

pub fn binary_file_error() -> ContentReadError {
    ContentReadError::NotSupported(
        t!("O arquivo contém dados binários e não pode ser pesquisado como texto simples.", "The file contains binary data and cannot be searched as plain text.").to_string(),
    )
}

/// Indica se o erro significa arquivo binário / codificação incompatível (para contagem separada de `skipped_binary`).
pub fn is_binary_skip_error(err: &ContentReadError) -> bool {
    match err {
        ContentReadError::NotSupported(msg) => {
            ["dados binários", "arquivo é binário", "bytes inválidos", "binary data", "file is binary", "invalid bytes"]
                .iter()
                .any(|mark| msg.contains(mark))
        }
        _ => false,
    }
}

/// Indica erro específico de bytes inválidos para UTF-8 (elegível para fallback Windows-1252 em `AutoUtf8OrLatin1`).
pub fn is_encoding_invalid_error(err: &ContentReadError) -> bool {
    matches!(err, ContentReadError::NotSupported(msg) if msg.contains("bytes inválidos") || msg.contains("invalid bytes"))
}

pub fn is_disallowed_control(c: char) -> bool {
    let code = c as u32;
    if code == 0 {
        return true;
    }
    if matches!(c, '\r' | '\n' | '\t' | '\x0C') {
        return false;
    }
    code <= 0x1F || (0x7F..=0x9F).contains(&code)
}

/// Parses `encoding="..."` or `encoding='...'` from an XML declaration `<?xml ... ?>` (max 1024 bytes).
fn extract_xml_declared_encoding(sample: &[u8]) -> Option<String> {
    let mut trimmed = sample;
    while let Some(&first) = trimmed.first() {
        if first <= 0x20 {
            trimmed = &trimmed[1..];
        } else {
            break;
        }
    }
    let after_open = trimmed.strip_prefix(b"<?xml")?;
    // Require word boundary after `<?xml`
    if let Some(&b) = after_open.first()
        && (b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let window = &after_open[..after_open.len().min(1024)];
    let decl_end = window
        .windows(2)
        .position(|w| w == b"?>")
        .unwrap_or(window.len());
    let decl = &window[..decl_end];

    let mut i = 0;
    while i + 8 <= decl.len() {
        let is_boundary = i == 0 || !(decl[i - 1].is_ascii_alphanumeric() || decl[i - 1] == b'_');
        if is_boundary && &decl[i..i + 8] == b"encoding" {
            let mut j = i + 8;
            while j < decl.len() && decl[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < decl.len() && decl[j] == b'=' {
                j += 1;
                while j < decl.len() && decl[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < decl.len() && (decl[j] == b'"' || decl[j] == b'\'') {
                    let quote = decl[j];
                    let start = j + 1;
                    if let Some(rel_end) = decl[start..].iter().position(|&b| b == quote) {
                        let raw = &decl[start..start + rel_end];
                        let name = String::from_utf8_lossy(raw).trim().to_string();
                        if !name.is_empty() {
                            return Some(name);
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

pub fn try_detect_bom(sample: &[u8]) -> Option<(ResolvedEncoding, usize)> {
    // UTF-32 must be checked before UTF-16 because UTF-32LE starts with 0xFF 0xFE.
    if sample.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        Some((ResolvedEncoding::Utf32Le, 4))
    } else if sample.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        Some((ResolvedEncoding::Utf32Be, 4))
    } else if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some((ResolvedEncoding::Utf8, 3))
    } else if sample.starts_with(&[0xFF, 0xFE]) {
        Some((ResolvedEncoding::Utf16Le, 2))
    } else if sample.starts_with(&[0xFE, 0xFF]) {
        Some((ResolvedEncoding::Utf16Be, 2))
    } else {
        None
    }
}

pub fn has_binary_signature(sample: &[u8]) -> bool {
    crate::core::binary_filter::has_binary_magic(sample)
}

pub fn resolve_encoding(
    sample: &[u8],
    selection: ContentEncoding,
) -> Result<(ResolvedEncoding, usize), ContentReadError> {
    match selection {
        ContentEncoding::Automatic => detect_encoding(sample),
        ContentEncoding::AutoUtf8OrLatin1 => detect_encoding_flexible(sample),
        ContentEncoding::Utf8 => {
            if let Some(bom) = try_detect_bom(sample) {
                return Ok(bom);
            }
            if has_binary_signature(sample) {
                return Err(binary_file_error());
            }
            Ok((ResolvedEncoding::Utf8, 0))
        }
        ContentEncoding::Iso88591 => {
            if let Some(bom) = try_detect_bom(sample) {
                return Ok(bom);
            }
            if has_binary_signature(sample) {
                return Err(binary_file_error());
            }
            Ok((ResolvedEncoding::Iso88591, 0))
        }
        ContentEncoding::Ibm850 => {
            if let Some(bom) = try_detect_bom(sample) {
                return Ok(bom);
            }
            if has_binary_signature(sample) {
                return Err(binary_file_error());
            }
            Ok((ResolvedEncoding::Ibm850, 0))
        }
        ContentEncoding::Windows1252 => {
            if let Some(bom) = try_detect_bom(sample) {
                return Ok(bom);
            }
            if has_binary_signature(sample) {
                return Err(binary_file_error());
            }
            Ok((ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252), 0))
        }
    }
}

fn detect_encoding_flexible(sample: &[u8]) -> Result<(ResolvedEncoding, usize), ContentReadError> {
    let (enc, skip) = detect_encoding(sample)?;
    // Se detect_encoding escolheu UTF-8 sem BOM/declaração XML, valida se a amostra é UTF-8 válida;
    // caso contenha bytes ISO-8859-1 / Windows-1252 legados (sem byte NUL), promove para Windows-1252.
    if enc == ResolvedEncoding::Utf8 && skip == 0 && extract_xml_declared_encoding(sample).is_none() {
        if memchr::memchr(0, sample).is_some() {
            return Err(binary_file_error());
        }
        if let Err(err) = simdutf8::compat::from_utf8(sample)
            && err.error_len().is_some()
        {
            return Ok((ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252), 0));
        }
    }
    Ok((enc, skip))
}

pub fn detect_encoding(sample: &[u8]) -> Result<(ResolvedEncoding, usize), ContentReadError> {
    if let Some(bom) = try_detect_bom(sample) {
        return Ok(bom);
    }
    // XML allows BOM-less UTF-16/UTF-32 identified by opening '<' / '<?'.
    if sample.starts_with(&[0x3C, 0x00, 0x00, 0x00]) {
        return Ok((ResolvedEncoding::Utf32Le, 0));
    }
    if sample.starts_with(&[0x00, 0x00, 0x00, 0x3C]) {
        return Ok((ResolvedEncoding::Utf32Be, 0));
    }
    if sample.starts_with(&[0x3C, 0x00, 0x3F, 0x00]) {
        return Ok((ResolvedEncoding::Utf16Le, 0));
    }
    if sample.starts_with(&[0x00, 0x3C, 0x00, 0x3F]) {
        return Ok((ResolvedEncoding::Utf16Be, 0));
    }
    if has_binary_signature(sample) {
        return Err(binary_file_error());
    }

    if let Some(label) = extract_xml_declared_encoding(sample) {
        let lower = label.to_ascii_lowercase();
        let resolved = match lower.as_str() {
            "utf-8" | "utf8" => Some(ResolvedEncoding::Utf8),
            "utf-16" | "utf-16le" | "utf16le" => Some(ResolvedEncoding::Utf16Le),
            "utf-16be" | "utf16be" => Some(ResolvedEncoding::Utf16Be),
            "utf-32" | "utf-32le" | "utf32le" => Some(ResolvedEncoding::Utf32Le),
            "utf-32be" | "utf32be" => Some(ResolvedEncoding::Utf32Be),
            "iso-8859-1" | "iso_8859-1" | "iso8859-1" | "latin1" | "l1" => {
                Some(ResolvedEncoding::Iso88591)
            }
            "ibm850" | "cp850" | "850" | "cspc850multilingual" => Some(ResolvedEncoding::Ibm850),
            _ => Encoding::for_label(lower.as_bytes()).map(ResolvedEncoding::EncodingRs),
        };
        if let Some(enc) = resolved {
            return Ok((enc, 0));
        }
        return Err(ContentReadError::NotSupported(tf!(
            "A codificação declarada no XML não é suportada: {label}.", "The encoding declared in the XML is not supported: {label}."
        )));
    }
    Ok((ResolvedEncoding::Utf8, 0))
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
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        if is_ooxml_ext(ext) || is_pdf_ext(ext) || is_legacy_office_ext(ext) {
            if !search_documents {
                return Err(ContentReadError::NotSupported(
                    t!("Ative a pesquisa Office/PDF para pesquisar o conteúdo deste documento.", "Enable Office/PDF search to search the content of this document.")
                        .to_string(),
                ));
            }
            if is_ooxml_ext(ext) {
                return read_office_xml(path, ext, cancel);
            }
            if is_pdf_ext(ext) {
                return read_pdf_linux(path, cancel);
            }
            return Err(ContentReadError::NotSupported(tf!(
                "A pesquisa de conteúdo em .{ext} (formato Office legado) requer conversão externa não disponível nativamente no Linux. Converta para .docx/.xlsx/.pptx ou PDF.", "Content search in .{ext} (legacy Office format) requires an external conversion that is not natively available on Linux. Convert to .docx/.xlsx/.pptx or PDF."
            )));
        }

        read_plain_text(path, content_encoding, cancel)
    }
}

fn read_plain_text(
    path: &Path,
    content_encoding: ContentEncoding,
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    match read_plain_text_once(path, content_encoding, false, cancel) {
        Err(err)
            if content_encoding == ContentEncoding::AutoUtf8OrLatin1
                && is_encoding_invalid_error(&err) =>
        {
            // Se um byte ISO-8859-1 / CP1252 aparecer após os 4 KiB iniciais, releia como Windows-1252.
            read_plain_text_once(path, content_encoding, true, cancel)
        }
        other => other,
    }
}

fn read_plain_text_once(
    path: &Path,
    content_encoding: ContentEncoding,
    force_latin1: bool,
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    // Um buffer de leitura por thread: criar e zerar 64 KiB a cada arquivo pesava mais que ler
    // um arquivo pequeno.
    thread_local! {
        static READ_BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(vec![0u8; 64 * 1024]);
    }
    READ_BUF.with_borrow_mut(|read_buf| {
        read_plain_text_with_buf(path, content_encoding, force_latin1, read_buf, cancel)
    })
}

fn read_plain_text_with_buf(
    path: &Path,
    content_encoding: ContentEncoding,
    force_latin1: bool,
    read_buf: &mut [u8],
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    let mut file = File::open(path)?;
    let mut first_count = 0usize;
    while first_count < 4096 {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let n = file.read(&mut read_buf[first_count..])?;
        if n == 0 {
            break;
        }
        first_count += n;
    }
    let (mut encoding, mut skip) = resolve_encoding(&read_buf[..first_count], content_encoding)?;
    if force_latin1 {
        if memchr::memchr(0, &read_buf[..first_count]).is_some() {
            return Err(binary_file_error());
        }
        encoding = ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252);
        skip = 0;
    }
    let mut decoder = StrictStreamDecoder::new(encoding);
    let mut chunk_text = String::new();
    let mut out = TextContentBuffer::new();
    let mut control_chars = 0u64;

    let process_chunk =
        |chunk: &str, out: &mut TextContentBuffer, control_chars: &mut u64| -> Result<(), ContentReadError> {
            if memchr::memchr(0, chunk.as_bytes()).is_some() {
                return Err(binary_file_error());
            }
            let (_, ctrl) = crate::core::binary_filter::count_disallowed_utf8_controls(chunk);
            *control_chars += ctrl;
            out.push_str(chunk)
        };

    if first_count > skip {
        let first = &read_buf[skip..first_count];
        if encoding == ResolvedEncoding::Utf8 && let Ok(valid) = simdutf8::compat::from_utf8(first) {
            process_chunk(valid, &mut out, &mut control_chars)?;
        } else {
            decoder.decode_chunk(first, false, &mut chunk_text)?;
            process_chunk(&chunk_text, &mut out, &mut control_chars)?;
        }
    }

    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let n = file.read(read_buf)?;
        if n == 0 {
            break;
        }
        if encoding == ResolvedEncoding::Utf8
            && decoder.has_no_carry()
            && let Ok(valid) = simdutf8::compat::from_utf8(&read_buf[..n])
        {
            process_chunk(valid, &mut out, &mut control_chars)?;
            continue;
        }
        chunk_text.clear();
        decoder.decode_chunk(&read_buf[..n], false, &mut chunk_text)?;
        process_chunk(&chunk_text, &mut out, &mut control_chars)?;
    }

    chunk_text.clear();
    decoder.decode_chunk(&[], true, &mut chunk_text)?;
    if !chunk_text.is_empty() {
        process_chunk(&chunk_text, &mut out, &mut control_chars)?;
    }

    if control_chars > 0 && control_chars.saturating_mul(100) > out.char_len() as u64 {
        return Err(binary_file_error());
    }
    if cancel.is_cancelled() {
        return Err(ContentReadError::Cancelled);
    }
    Ok(out.into_string())
}

fn read_pdf_linux(path: &Path, cancel: &CancelToken) -> Result<String, ContentReadError> {
    crate::platform::tools::extract_pdf_text(path, cancel, MAX_TEXT_CHARACTERS).map_err(|err| {
        match err {
            crate::platform::PdfExtractError::Cancelled => ContentReadError::Cancelled,
            crate::platform::PdfExtractError::NotSupported(msg) => ContentReadError::NotSupported(msg),
            crate::platform::PdfExtractError::Io(io_err) => ContentReadError::Io(io_err),
        }
    })
}

struct ZipPart {
    wayfinder: ZipArchiveEntryWayfinder,
    method: CompressionMethod,
    encrypted: bool,
}

enum ZipPartReader<'a> {
    Stored(ZipVerifier<ZipReader<&'a FileReader>>),
    Deflated(ZipVerifier<DeflateDecoder<BufReader<ZipReader<&'a FileReader>>>>),
}

impl Read for ZipPartReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            ZipPartReader::Stored(r) => r.read(buf),
            ZipPartReader::Deflated(r) => r.read(buf),
        }
    }
}

fn open_zip_part<'a>(
    archive: &'a ZipArchive<FileReader>,
    part: &ZipPart,
) -> Result<ZipPartReader<'a>, ContentReadError> {
    if part.encrypted {
        return Err(zip_err_msg());
    }
    let entry = archive.get_entry(part.wayfinder).map_err(zip_err)?;
    match part.method {
        CompressionMethod::STORE => {
            let reader = entry.reader();
            Ok(ZipPartReader::Stored(entry.verifying_reader(reader)))
        }
        CompressionMethod::DEFLATE => {
            let reader = BufReader::with_capacity(64 * 1024, entry.reader());
            let decoder = DeflateDecoder::new(reader);
            Ok(ZipPartReader::Deflated(entry.verifying_reader(decoder)))
        }
        _ => Err(zip_err_msg()),
    }
}

fn read_office_xml(
    path: &Path,
    ext: &str,
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    if cancel.is_cancelled() {
        return Err(ContentReadError::Cancelled);
    }
    let file = File::open(path)?;
    let mut zip_buf = vec![0u8; rawzip::RECOMMENDED_BUFFER_SIZE];
    let archive = ZipArchive::from_file(file, &mut zip_buf).map_err(zip_err)?;

    let mut parts: HashMap<String, ZipPart> = HashMap::new();
    {
        let mut entries = archive.entries(&mut zip_buf);
        while let Some(entry) = entries.next_entry().map_err(zip_err)? {
            if entry.is_dir() {
                continue;
            }
            if let Ok(normalized) = entry.file_path().try_normalize() {
                let name = normalized.as_ref().to_string();
                parts.entry(name).or_insert(ZipPart {
                    wayfinder: entry.wayfinder(),
                    method: entry.compression_method(),
                    encrypted: entry.flags().is_encrypted(),
                });
            }
        }
    }

    let mut output = TextContentBuffer::new();

    if is_word_ext(ext) {
        let Some(doc_part) = parts.get("word/document.xml") else {
            return Err(ContentReadError::InvalidData(
                t!("O documento Word não contém a parte principal esperada.", "The Word document does not contain the expected main part.").to_string(),
            ));
        };
        {
            let entry = open_zip_part(&archive, doc_part)?;
            extract_paragraphs(entry, WORD_NS_TRANSITIONAL, WORD_NS_STRICT, true, &mut output, cancel)?;
        }
        let mut supplements: Vec<&str> = parts
            .keys()
            .map(String::as_str)
            .filter(|n| is_word_supplement(n))
            .collect();
        supplements.sort_by_key(|n| word_supplement_order(n));
        for name in supplements {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            output.push_char('\n')?;
            let entry = open_zip_part(&archive, &parts[name])?;
            extract_paragraphs(entry, WORD_NS_TRANSITIONAL, WORD_NS_STRICT, true, &mut output, cancel)?;
        }
    } else if is_excel_ext(ext) {
        let shared_strings = if let Some(part) = parts.get("xl/sharedStrings.xml") {
            let entry = open_zip_part(&archive, part)?;
            read_shared_strings(entry, cancel)?
        } else {
            Vec::new()
        };
        let mut sheets: Vec<&str> = parts
            .keys()
            .map(String::as_str)
            .filter(|n| is_numbered_part(n, "xl/worksheets/sheet"))
            .collect();
        sheets.sort_by_key(|n| extract_part_number(n, "xl/worksheets/sheet"));
        if sheets.is_empty() {
            return Err(ContentReadError::InvalidData(
                t!("A planilha não contém páginas XML compatíveis.", "The spreadsheet does not contain compatible XML sheets.").to_string(),
            ));
        }
        for name in sheets {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            let entry = open_zip_part(&archive, &parts[name])?;
            extract_sheet(entry, &shared_strings, &mut output, cancel)?;
            output.push_char('\n')?;
        }
    } else {
        let mut slides: Vec<&str> = parts
            .keys()
            .map(String::as_str)
            .filter(|n| is_numbered_part(n, "ppt/slides/slide"))
            .collect();
        slides.sort_by_key(|n| extract_part_number(n, "ppt/slides/slide"));
        if slides.is_empty() {
            return Err(ContentReadError::InvalidData(
                t!("A apresentação não contém slides XML compatíveis.", "The presentation does not contain compatible XML slides.").to_string(),
            ));
        }
        for name in slides {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            let entry = open_zip_part(&archive, &parts[name])?;
            extract_paragraphs(
                entry,
                DRAWING_NS_TRANSITIONAL,
                DRAWING_NS_STRICT,
                false,
                &mut output,
                cancel,
            )?;
            output.push_char('\n')?;
        }
        let mut notes: Vec<&str> = parts
            .keys()
            .map(String::as_str)
            .filter(|n| is_numbered_part(n, "ppt/notesSlides/notesSlide"))
            .collect();
        notes.sort_by_key(|n| extract_part_number(n, "ppt/notesSlides/notesSlide"));
        for name in notes {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            let entry = open_zip_part(&archive, &parts[name])?;
            extract_paragraphs(
                entry,
                DRAWING_NS_TRANSITIONAL,
                DRAWING_NS_STRICT,
                false,
                &mut output,
                cancel,
            )?;
            output.push_char('\n')?;
        }
    }

    if cancel.is_cancelled() {
        return Err(ContentReadError::Cancelled);
    }
    Ok(output.into_string())
}

fn zip_err_msg() -> ContentReadError {
    ContentReadError::InvalidData(
        t!("O arquivo Office está corrompido, criptografado ou não usa o formato XML compactado compatível.", "The Office file is corrupted, encrypted or does not use the supported compressed XML format.")
            .to_string(),
    )
}

fn zip_err(_: rawzip::Error) -> ContentReadError {
    zip_err_msg()
}

fn xml_err() -> ContentReadError {
    ContentReadError::InvalidData(
        t!("O documento Office contém XML inválido, DTD proibido ou uma parte XML acima do limite de leitura.", "The Office document contains invalid XML, a forbidden DTD or an XML part above the read limit.")
            .to_string(),
    )
}

fn is_numbered_part(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    let Some(num) = rest.strip_suffix(".xml") else {
        return false;
    };
    !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit())
}

fn extract_part_number(name: &str, prefix: &str) -> u32 {
    name.strip_prefix(prefix)
        .and_then(|r| r.strip_suffix(".xml"))
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(u32::MAX)
}

fn is_word_supplement(name: &str) -> bool {
    is_numbered_part(name, "word/header")
        || is_numbered_part(name, "word/footer")
        || matches!(
            name,
            "word/footnotes.xml" | "word/endnotes.xml" | "word/comments.xml"
        )
}

fn word_supplement_order(name: &str) -> (u8, u32, String) {
    if is_numbered_part(name, "word/header") {
        (0, extract_part_number(name, "word/header"), name.to_string())
    } else if is_numbered_part(name, "word/footer") {
        (1, extract_part_number(name, "word/footer"), name.to_string())
    } else {
        (2, 0, name.to_string())
    }
}

fn matches_ns(ns: ResolveResult<'_>, transitional: &str, strict: &str) -> bool {
    match ns {
        ResolveResult::Bound(b) => b.as_ref() == transitional || b.as_ref() == strict,
        _ => false,
    }
}

fn resolve_general_ref(e: &BytesRef<'_>) -> Result<Cow<'static, str>, ContentReadError> {
    if let Some(ch) = e.resolve_char_ref().map_err(|_| xml_err())? {
        return Ok(Cow::Owned(ch.to_string()));
    }
    resolve_xml_entity(e.as_ref())
        .map(Cow::Borrowed)
        .ok_or_else(xml_err)
}

fn extract_paragraphs<R: Read>(
    reader_src: R,
    ns_transitional: &str,
    ns_strict: &str,
    word: bool,
    destination: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let limited = reader_src.take(MAX_XML_BYTES + 1);
    let mut reader = NsReader::from_reader(BufReader::new(limited));
    let mut buf = Vec::with_capacity(4096);
    let mut depth: i32 = 0;
    let mut text_depth: i32 = -1;
    let mut xml_version = XmlVersion::Implicit1_0;

    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if reader.buffer_position() > MAX_XML_BYTES {
            return Err(xml_err());
        }
        buf.clear();
        let (ns, event) = reader.read_resolved_event_into(&mut buf).map_err(|_| xml_err())?;
        match event {
            Event::Decl(e) => {
                if let Ok(v) = e.xml_version() {
                    xml_version = v;
                }
            }
            Event::DocType(_) => return Err(xml_err()),
            Event::Start(e) => {
                let current_depth = depth;
                depth += 1;
                if matches_ns(ns, ns_transitional, ns_strict) {
                    let local = e.local_name();
                    match local.as_ref() {
                        "t" => text_depth = current_depth,
                        "br" => destination.push_char('\n')?,
                        "cr" if word => destination.push_char('\n')?,
                        "tab" if word => destination.push_char('\t')?,
                        _ => {}
                    }
                }
            }
            Event::Empty(e) => {
                if matches_ns(ns, ns_transitional, ns_strict) {
                    let local = e.local_name();
                    match local.as_ref() {
                        "br" => destination.push_char('\n')?,
                        "cr" if word => destination.push_char('\n')?,
                        "tab" if word => destination.push_char('\t')?,
                        "p" => destination.push_char('\n')?,
                        "tc" if word => destination.push_char('\t')?,
                        _ => {}
                    }
                }
            }
            Event::Text(e) => {
                if text_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    destination.push_str(&text)?;
                }
            }
            Event::GeneralRef(e) => {
                if text_depth >= 0 {
                    let text = resolve_general_ref(&e)?;
                    destination.push_str(&text)?;
                }
            }
            Event::CData(e) => {
                if text_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    destination.push_str(&text)?;
                }
            }
            Event::End(e) => {
                depth -= 1;
                if matches_ns(ns, ns_transitional, ns_strict) {
                    let local = e.local_name();
                    match local.as_ref() {
                        "t" if depth == text_depth => text_depth = -1,
                        "p" => destination.push_char('\n')?,
                        "tc" if word => destination.push_char('\t')?,
                        _ => {}
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn read_shared_strings<R: Read>(
    reader_src: R,
    cancel: &CancelToken,
) -> Result<Vec<String>, ContentReadError> {
    let limited = reader_src.take(MAX_XML_BYTES + 1);
    let mut reader = NsReader::from_reader(BufReader::new(limited));
    let mut buf = Vec::with_capacity(4096);
    let mut strings = Vec::new();
    let mut current = String::new();
    let mut in_si = false;
    let mut depth: i32 = 0;
    let mut item_depth: i32 = -1;
    let mut text_depth: i32 = -1;
    let mut phonetic_depth: i32 = -1;
    let mut total_chars: usize = 0;
    let mut xml_version = XmlVersion::Implicit1_0;

    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if reader.buffer_position() > MAX_XML_BYTES {
            return Err(xml_err());
        }
        buf.clear();
        let (ns, event) = reader.read_resolved_event_into(&mut buf).map_err(|_| xml_err())?;
        match event {
            Event::Decl(e) => {
                if let Ok(v) = e.xml_version() {
                    xml_version = v;
                }
            }
            Event::DocType(_) => return Err(xml_err()),
            Event::Start(e) => {
                let current_depth = depth;
                depth += 1;
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT) {
                    match e.local_name().as_ref() {
                        "si" => {
                            current.clear();
                            in_si = true;
                            item_depth = current_depth;
                        }
                        "rPh" if in_si => phonetic_depth = current_depth,
                        "t" if in_si && phonetic_depth < 0 => text_depth = current_depth,
                        _ => {}
                    }
                }
            }
            Event::Empty(e) => {
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT)
                    && e.local_name().as_ref() == "si"
                {
                    if strings.len() >= 1_000_000 {
                        return Err(ContentReadError::InvalidData(
                            t!("A planilha excede o limite de um milhão de textos compartilhados para pesquisa.", "The spreadsheet exceeds the limit of one million shared strings for searching.")
                                .to_string(),
                        ));
                    }
                    strings.push(String::new());
                }
            }
            Event::Text(e) => {
                if in_si && text_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    let c = text.chars().count();
                    total_chars = total_chars.saturating_add(c);
                    if total_chars > MAX_TEXT_CHARACTERS {
                        return Err(TextContentBuffer::size_limit());
                    }
                    current.push_str(&text);
                }
            }
            Event::GeneralRef(e) => {
                if in_si && text_depth >= 0 {
                    let text = resolve_general_ref(&e)?;
                    let c = text.chars().count();
                    total_chars = total_chars.saturating_add(c);
                    if total_chars > MAX_TEXT_CHARACTERS {
                        return Err(TextContentBuffer::size_limit());
                    }
                    current.push_str(&text);
                }
            }
            Event::CData(e) => {
                if in_si && text_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    let c = text.chars().count();
                    total_chars = total_chars.saturating_add(c);
                    if total_chars > MAX_TEXT_CHARACTERS {
                        return Err(TextContentBuffer::size_limit());
                    }
                    current.push_str(&text);
                }
            }
            Event::End(e) => {
                depth -= 1;
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT) {
                    if depth == text_depth {
                        text_depth = -1;
                    }
                    if depth == phonetic_depth {
                        phonetic_depth = -1;
                    }
                    if e.local_name().as_ref() == "si" && depth == item_depth {
                        if strings.len() >= 1_000_000 {
                            return Err(ContentReadError::InvalidData(
                                t!("A planilha excede o limite de um milhão de textos compartilhados para pesquisa.", "The spreadsheet exceeds the limit of one million shared strings for searching.")
                                    .to_string(),
                            ));
                        }
                        strings.push(std::mem::take(&mut current));
                        in_si = false;
                        item_depth = -1;
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(strings)
}

fn extract_sheet<R: Read>(
    reader_src: R,
    strings: &[String],
    destination: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let limited = reader_src.take(MAX_XML_BYTES + 1);
    let mut reader = NsReader::from_reader(BufReader::new(limited));
    let mut buf = Vec::with_capacity(4096);
    // Single reusable cell buffer — avoids per-cell heap allocation overhead.
    let mut cell_value = String::with_capacity(256);
    let mut cell_type = String::with_capacity(16);
    let mut in_cell = false;
    let mut depth: i32 = 0;
    let mut data_depth: i32 = -1;
    let mut cell_depth: i32 = -1;
    let mut value_depth: i32 = -1;
    let mut phonetic_depth: i32 = -1;
    let mut xml_version = XmlVersion::Implicit1_0;

    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if reader.buffer_position() > MAX_XML_BYTES {
            return Err(xml_err());
        }
        buf.clear();
        let (ns, event) = reader.read_resolved_event_into(&mut buf).map_err(|_| xml_err())?;
        match event {
            Event::Decl(e) => {
                if let Ok(v) = e.xml_version() {
                    xml_version = v;
                }
            }
            Event::DocType(_) => return Err(xml_err()),
            Event::Start(e) => {
                let current_depth = depth;
                depth += 1;
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT) {
                    match e.local_name().as_ref() {
                        "sheetData" => data_depth = current_depth,
                        "c" if data_depth >= 0 => {
                            cell_depth = current_depth;
                            in_cell = true;
                            cell_value.clear();
                            cell_type.clear();
                            for attr in e.attributes().flatten() {
                                if attr.key.as_ref() == "t" {
                                    if let Ok(v) = attr.normalized_value(xml_version) {
                                        cell_type.push_str(&v);
                                    }
                                    break;
                                }
                            }
                        }
                        "rPh" if in_cell => phonetic_depth = current_depth,
                        "v" if in_cell => value_depth = current_depth,
                        "t" if in_cell && cell_type == "inlineStr" && phonetic_depth < 0 => {
                            value_depth = current_depth
                        }
                        _ => {}
                    }
                }
            }
            Event::Empty(e) => {
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT) {
                    match e.local_name().as_ref() {
                        "c" if data_depth >= 0 => destination.push_char('\t')?,
                        "row" if data_depth >= 0 => destination.push_char('\n')?,
                        _ => {}
                    }
                }
            }
            Event::Text(e) => {
                if in_cell && value_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    cell_value.push_str(&text);
                }
            }
            Event::GeneralRef(e) => {
                if in_cell && value_depth >= 0 {
                    let text = resolve_general_ref(&e)?;
                    cell_value.push_str(&text);
                }
            }
            Event::CData(e) => {
                if in_cell && value_depth >= 0 {
                    let text = e.xml_content(xml_version);
                    cell_value.push_str(&text);
                }
            }
            Event::End(e) => {
                depth -= 1;
                if matches_ns(ns, SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT) {
                    if depth == value_depth {
                        value_depth = -1;
                    }
                    if depth == phonetic_depth {
                        phonetic_depth = -1;
                    }
                    match e.local_name().as_ref() {
                        "c" if depth == cell_depth => {
                            if cell_type == "s" {
                                let idx = cell_value.trim().parse::<usize>().map_err(|_| {
                                    ContentReadError::InvalidData(
                                        t!("A planilha contém uma referência inválida a texto compartilhado.", "The spreadsheet contains an invalid reference to a shared string.")
                                            .to_string(),
                                    )
                                })?;
                                let resolved = strings.get(idx).ok_or_else(|| {
                                    ContentReadError::InvalidData(
                                        t!("A planilha contém uma referência inválida a texto compartilhado.", "The spreadsheet contains an invalid reference to a shared string.")
                                            .to_string(),
                                    )
                                })?;
                                destination.push_str(resolved)?;
                            } else if cell_type == "b" && (cell_value == "0" || cell_value == "1") {
                                destination.push_str(if cell_value == "1" {
                                    "TRUE"
                                } else {
                                    "FALSE"
                                })?;
                            } else {
                                destination.push_str(&cell_value)?;
                            }
                            destination.push_char('\t')?;
                            in_cell = false;
                            cell_depth = -1;
                        }
                        "row" if data_depth >= 0 => destination.push_char('\n')?,
                        "sheetData" if depth == data_depth => data_depth = -1,
                        _ => {}
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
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

    fn char_len(&self) -> usize {
        self.chars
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
        let count = s.chars().count();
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
