//! Detecção de codificação e decodificação estrita em blocos.
use encoding_rs::Encoding;

use super::ContentReadError;
use crate::core::binary_filter::has_binary_magic;
use crate::core::search_query::ContentEncoding;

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
            ResolvedEncoding::Utf16Le => {
                Some(encoding_rs::UTF_16LE.new_decoder_without_bom_handling())
            }
            ResolvedEncoding::Utf16Be => {
                Some(encoding_rs::UTF_16BE.new_decoder_without_bom_handling())
            }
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
            ResolvedEncoding::Utf16Le
            | ResolvedEncoding::Utf16Be
            | ResolvedEncoding::Utf32Le
            | ResolvedEncoding::Utf32Be => self.decode_wide(input, eof, out),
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
            let width = self.carry[0].leading_ones() as usize;
            let need = (width - self.carry_len).min(input.len());
            self.carry[self.carry_len..self.carry_len + need].copy_from_slice(&input[..need]);
            self.carry_len += need;
            match std::str::from_utf8(&self.carry[..self.carry_len]) {
                Ok(ch) => out.push_str(ch),
                Err(err) if !eof && err.error_len().is_none() => return Ok(()),
                Err(_) => return Err(ContentReadError::InvalidEncoding),
            }
            self.carry_len = 0;
            input = &input[need..];
        }

        if !input.is_empty() {
            match simdutf8::compat::from_utf8(input) {
                Ok(s) => {
                    out.push_str(s);
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0 {
                        // SAFETY: a validação SIMD garantiu o prefixo até valid_up_to().
                        out.push_str(unsafe { std::str::from_utf8_unchecked(&input[..valid]) });
                    }
                    if err.error_len().is_some() {
                        return Err(ContentReadError::InvalidEncoding);
                    }
                    // Incomplete UTF-8 sequence at end of chunk (1..=3 bytes).
                    let tail = &input[valid..];
                    if eof {
                        return Err(ContentReadError::InvalidEncoding);
                    }
                    self.carry[..tail.len()].copy_from_slice(tail);
                    self.carry_len = tail.len();
                }
            }
        }

        Ok(())
    }

    /// Mantém só uma unidade incompleta (ou o início de um par substituto).
    /// O restante de cada bloco é decodificado diretamente da fatia de entrada.
    fn decode_wide(
        &mut self,
        mut input: &[u8],
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        let utf16 = self.rs_decoder.is_some();
        let le = matches!(
            self.encoding,
            ResolvedEncoding::Utf16Le | ResolvedEncoding::Utf32Le
        );
        let high_surrogate = |unit: &[u8]| (0xd8..=0xdb).contains(&unit[usize::from(le)]);
        if self.carry_len != 0 {
            let mut prefix = self.carry;
            let count = input.len().min(prefix.len() - self.carry_len);
            prefix[self.carry_len..self.carry_len + count].copy_from_slice(&input[..count]);
            let available = self.carry_len + count;
            let width = if utf16 && available >= 2 && !high_surrogate(&prefix) {
                2
            } else {
                4
            };
            if available < width {
                self.carry = prefix;
                self.carry_len = available;
                return if eof {
                    Err(ContentReadError::InvalidEncoding)
                } else {
                    Ok(())
                };
            }
            input = &input[width - self.carry_len..];
            if utf16 {
                self.decode_encoding_rs(&prefix[..width], false, out)?;
            } else {
                out.push(utf32_char(prefix, le)?);
            }
        }

        let tail = if utf16 {
            let mut end = input.len() & !1;
            if end >= 2 && high_surrogate(&input[end - 2..end]) {
                end -= 2;
            }
            self.decode_encoding_rs(&input[..end], eof, out)?;
            &input[end..]
        } else {
            let (units, tail) = input.as_chunks::<4>();
            for &unit in units {
                out.push(utf32_char(unit, le)?);
            }
            tail
        };
        if eof && !tail.is_empty() {
            return Err(ContentReadError::InvalidEncoding);
        }
        self.carry[..tail.len()].copy_from_slice(tail);
        self.carry_len = tail.len();
        Ok(())
    }

    fn decode_encoding_rs(
        &mut self,
        mut input: &[u8],
        eof: bool,
        out: &mut String,
    ) -> Result<(), ContentReadError> {
        let dec = self.rs_decoder.as_mut().unwrap();
        loop {
            out.reserve(
                dec.max_utf8_buffer_length_without_replacement(input.len())
                    .ok_or(ContentReadError::InvalidEncoding)?,
            );
            let (result, read) = dec.decode_to_string_without_replacement(input, out, eof);
            input = &input[read..];
            match result {
                encoding_rs::DecoderResult::InputEmpty => break,
                encoding_rs::DecoderResult::OutputFull => continue,
                encoding_rs::DecoderResult::Malformed(_, _) => {
                    return Err(ContentReadError::InvalidEncoding);
                }
            }
        }
        Ok(())
    }
}

fn utf32_char(bytes: [u8; 4], le: bool) -> Result<char, ContentReadError> {
    let code = if le {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    };
    char::from_u32(code).ok_or(ContentReadError::InvalidEncoding)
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

pub fn detect_encoding(sample: &[u8]) -> Result<(ResolvedEncoding, usize), ContentReadError> {
    resolve_encoding(sample, ContentEncoding::Automatic)
}

pub fn resolve_encoding(
    sample: &[u8],
    selection: ContentEncoding,
) -> Result<(ResolvedEncoding, usize), ContentReadError> {
    if let Some(bom) = try_detect_bom(sample) {
        return Ok(bom);
    }
    if has_binary_magic(sample) {
        return Err(ContentReadError::BinaryFile);
    }
    let encoding = match selection {
        ContentEncoding::Utf8 => ResolvedEncoding::Utf8,
        ContentEncoding::Iso88591 => ResolvedEncoding::Iso88591,
        ContentEncoding::Ibm850 => ResolvedEncoding::Ibm850,
        ContentEncoding::Windows1252 => ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252),
        ContentEncoding::Automatic | ContentEncoding::AutoUtf8OrLatin1 => {
            if let Some(enc) = xml_encoding(sample)? {
                enc
            } else if selection == ContentEncoding::AutoUtf8OrLatin1 {
                if memchr::memchr(0, sample).is_some() {
                    return Err(ContentReadError::BinaryFile);
                }
                // Uma sequência incompleta no fim da amostra pode continuar no próximo bloco.
                if simdutf8::compat::from_utf8(sample).is_err_and(|err| err.error_len().is_some()) {
                    ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252)
                } else {
                    ResolvedEncoding::Utf8
                }
            } else {
                ResolvedEncoding::Utf8
            }
        }
    };
    Ok((encoding, 0))
}

fn xml_encoding(sample: &[u8]) -> Result<Option<ResolvedEncoding>, ContentReadError> {
    // Um XML sem BOM pode começar com '<' ou '<?' em UTF-16 ou UTF-32.
    match sample {
        [b'<', 0, 0, 0, ..] => return Ok(Some(ResolvedEncoding::Utf32Le)),
        [0, 0, 0, b'<', ..] => return Ok(Some(ResolvedEncoding::Utf32Be)),
        [b'<', 0, b'?', 0, ..] => return Ok(Some(ResolvedEncoding::Utf16Le)),
        [0, b'<', 0, b'?', ..] => return Ok(Some(ResolvedEncoding::Utf16Be)),
        _ => {}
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
            return Ok(Some(enc));
        }
        return Err(ContentReadError::NotSupported(tf!(
            "A codificação declarada no XML não é suportada: {label}.",
            "The encoding declared in the XML is not supported: {label}."
        )));
    }
    Ok(None)
}
