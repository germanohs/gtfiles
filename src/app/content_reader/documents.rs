//! Extração de texto em PDF e nas partes XML de documentos Office.
use super::{ContentReadError, MAX_TEXT_CHARACTERS, TextContentBuffer};
use crate::core::binary_filter::DocumentKind;
use crate::core::operation_progress::CancelToken;
use flate2::bufread::DeflateDecoder;
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesRef, Event};
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use rawzip::{
    CompressionMethod, FileReader, ZipArchive, ZipArchiveEntryWayfinder, ZipReader, ZipVerifier,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

const MAX_XML_BYTES: u64 = (MAX_TEXT_CHARACTERS as u64) * 8;

const WORD_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WORD_NS_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const DRAWING_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DRAWING_NS_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";
const SHEET_NS_TRANSITIONAL: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const SHEET_NS_STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

pub(super) fn read_pdf(path: &Path, cancel: &CancelToken) -> Result<String, ContentReadError> {
    crate::platform::tools::extract_pdf_text(path, cancel, MAX_TEXT_CHARACTERS).map_err(|err| {
        match err {
            crate::platform::PdfExtractError::Cancelled => ContentReadError::Cancelled,
            crate::platform::PdfExtractError::NotSupported(msg) => {
                ContentReadError::NotSupported(msg)
            }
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

pub(super) fn read_office_xml(
    path: &Path,
    kind: DocumentKind,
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

    let numbered_parts = |prefix: &str| {
        let mut names: Vec<_> = parts
            .keys()
            .map(String::as_str)
            .filter(|name| is_numbered_part(name, prefix))
            .collect();
        names.sort_by_cached_key(|name| extract_part_number(name, prefix));
        names
    };

    if kind == DocumentKind::Word {
        let Some(doc_part) = parts.get("word/document.xml") else {
            return Err(ContentReadError::InvalidData(
                t!(
                    "O documento Word não contém a parte principal esperada.",
                    "The Word document does not contain the expected main part."
                )
                .to_string(),
            ));
        };
        {
            let entry = open_zip_part(&archive, doc_part)?;
            extract_paragraphs(
                entry,
                WORD_NS_TRANSITIONAL,
                WORD_NS_STRICT,
                true,
                &mut output,
                cancel,
            )?;
        }
        let mut supplements: Vec<&str> = parts
            .keys()
            .map(String::as_str)
            .filter(|n| is_word_supplement(n))
            .collect();
        supplements.sort_by(|a, b| word_supplement_order(a).cmp(&word_supplement_order(b)));
        for name in supplements {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }
            output.push_char('\n')?;
            let entry = open_zip_part(&archive, &parts[name])?;
            extract_paragraphs(
                entry,
                WORD_NS_TRANSITIONAL,
                WORD_NS_STRICT,
                true,
                &mut output,
                cancel,
            )?;
        }
    } else if kind == DocumentKind::Excel {
        let shared_strings = if let Some(part) = parts.get("xl/sharedStrings.xml") {
            let entry = open_zip_part(&archive, part)?;
            read_shared_strings(entry, cancel)?
        } else {
            Vec::new()
        };
        let sheets = numbered_parts("xl/worksheets/sheet");
        if sheets.is_empty() {
            return Err(ContentReadError::InvalidData(
                t!(
                    "A planilha não contém páginas XML compatíveis.",
                    "The spreadsheet does not contain compatible XML sheets."
                )
                .to_string(),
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
        let slides = numbered_parts("ppt/slides/slide");
        if slides.is_empty() {
            return Err(ContentReadError::InvalidData(
                t!(
                    "A apresentação não contém slides XML compatíveis.",
                    "The presentation does not contain compatible XML slides."
                )
                .to_string(),
            ));
        }
        let notes = numbered_parts("ppt/notesSlides/notesSlide");
        for name in slides.into_iter().chain(notes) {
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

fn word_supplement_order(name: &str) -> (u8, u32, &str) {
    if is_numbered_part(name, "word/header") {
        (0, extract_part_number(name, "word/header"), name)
    } else if is_numbered_part(name, "word/footer") {
        (1, extract_part_number(name, "word/footer"), name)
    } else {
        (2, 0, name)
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

/// Regras comuns às partes XML do Office. Mantém a profundidade de todos os
/// elementos, inclusive os de outros namespaces, sem montar uma árvore na memória.
fn visit_xml(
    source: impl Read,
    namespaces: (&str, &str),
    cancel: &CancelToken,
    mut visit: impl FnMut(Event<'_>, i32, XmlVersion) -> Result<(), ContentReadError>,
) -> Result<(), ContentReadError> {
    let mut reader = NsReader::from_reader(BufReader::new(source.take(MAX_XML_BYTES + 1)));
    let mut buf = Vec::with_capacity(4096);
    let mut depth = 0;
    let mut version = XmlVersion::Implicit1_0;
    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        buf.clear();
        let (ns, event) = reader
            .read_resolved_event_into(&mut buf)
            .map_err(|_| xml_err())?;
        let expected = matches_ns(ns, namespaces.0, namespaces.1);
        if reader.buffer_position() > MAX_XML_BYTES {
            return Err(xml_err());
        }
        match event {
            Event::Decl(e) => {
                if let Ok(v) = e.xml_version() {
                    version = v;
                }
            }
            Event::DocType(_) => return Err(xml_err()),
            Event::Start(_) => {
                if expected {
                    visit(event, depth, version)?;
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if expected {
                    visit(event, depth, version)?;
                }
            }
            Event::Empty(_) if expected => visit(event, depth, version)?,
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                visit(event, depth, version)?
            }
            Event::Eof if depth == 0 => return Ok(()),
            Event::Eof => return Err(xml_err()),
            _ => {}
        }
    }
}

fn xml_text(event: Event<'_>, version: XmlVersion) -> Result<Cow<'_, str>, ContentReadError> {
    match event {
        Event::Text(text) => Ok(text.xml_content(version)),
        Event::CData(text) => Ok(text.xml_content(version)),
        Event::GeneralRef(e) => resolve_general_ref(&e),
        _ => Ok(Cow::Borrowed("")),
    }
}

fn extract_paragraphs(
    source: impl Read,
    ns_transitional: &str,
    ns_strict: &str,
    word: bool,
    destination: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let mut text_depth = -1;
    visit_xml(
        source,
        (ns_transitional, ns_strict),
        cancel,
        |event, depth, version| {
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                    "t" if !empty => text_depth = depth,
                    "br" => destination.push_char('\n')?,
                    "cr" if word => destination.push_char('\n')?,
                    "tab" if word => destination.push_char('\t')?,
                    "p" if empty => destination.push_char('\n')?,
                    "tc" if empty && word => destination.push_char('\t')?,
                    _ => {}
                },
                Event::End(e) => match e.local_name().as_ref() {
                    "t" if depth == text_depth => text_depth = -1,
                    "p" => destination.push_char('\n')?,
                    "tc" if word => destination.push_char('\t')?,
                    _ => {}
                },
                _ if text_depth >= 0 => destination.push_str(&xml_text(event, version)?)?,
                _ => {}
            }
            Ok(())
        },
    )
}

const SHEET_NAMESPACES: (&str, &str) = (SHEET_NS_TRANSITIONAL, SHEET_NS_STRICT);

fn read_shared_strings(
    source: impl Read,
    cancel: &CancelToken,
) -> Result<Vec<String>, ContentReadError> {
    let mut strings = Vec::new();
    let mut current = String::new();
    let mut item_depth = -1;
    let mut text_depth = -1;
    let mut phonetic_depth = -1;
    let mut total_chars = 0usize;
    let mut push = |text: String| {
        if strings.len() >= 1_000_000 {
            return Err(ContentReadError::InvalidData(
                t!("A planilha excede o limite de um milhão de textos compartilhados para pesquisa.", "The spreadsheet exceeds the limit of one million shared strings for searching.").to_owned(),
            ));
        }
        strings.push(text);
        Ok(())
    };
    visit_xml(source, SHEET_NAMESPACES, cancel, |event, depth, version| {
        match event {
            Event::Start(e) => match e.local_name().as_ref() {
                "si" => {
                    current.clear();
                    item_depth = depth;
                }
                "rPh" if item_depth >= 0 => phonetic_depth = depth,
                "t" if item_depth >= 0 && phonetic_depth < 0 => text_depth = depth,
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == "si" => push(String::new())?,
            Event::End(e) => {
                if depth == text_depth {
                    text_depth = -1;
                }
                if depth == phonetic_depth {
                    phonetic_depth = -1;
                }
                if e.local_name().as_ref() == "si" && depth == item_depth {
                    push(std::mem::take(&mut current))?;
                    item_depth = -1;
                }
            }
            _ if item_depth >= 0 && text_depth >= 0 => {
                let text = xml_text(event, version)?;
                total_chars = total_chars.saturating_add(text.chars().count());
                if total_chars > MAX_TEXT_CHARACTERS {
                    return Err(TextContentBuffer::size_limit());
                }
                current.push_str(&text);
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(strings)
}

fn extract_sheet(
    source: impl Read,
    strings: &[String],
    destination: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let mut cell_value = String::with_capacity(256);
    let mut cell_type = String::with_capacity(16);
    let mut data_depth = -1;
    let mut cell_depth = -1;
    let mut value_depth = -1;
    let mut phonetic_depth = -1;
    visit_xml(source, SHEET_NAMESPACES, cancel, |event, depth, version| {
        match event {
            Event::Start(e) => match e.local_name().as_ref() {
                "sheetData" => data_depth = depth,
                "c" if data_depth >= 0 => {
                    cell_depth = depth;
                    cell_value.clear();
                    cell_type.clear();
                    if let Some(attr) = e.attributes().flatten().find(|a| a.key.as_ref() == "t")
                        && let Ok(v) = attr.normalized_value(version)
                    {
                        cell_type.push_str(&v);
                    }
                }
                "rPh" if cell_depth >= 0 => phonetic_depth = depth,
                "v" if cell_depth >= 0 => value_depth = depth,
                "t" if cell_depth >= 0 && cell_type == "inlineStr" && phonetic_depth < 0 => {
                    value_depth = depth
                }
                _ => {}
            },
            Event::Empty(e) if data_depth >= 0 => match e.local_name().as_ref() {
                "c" => destination.push_char('\t')?,
                "row" => destination.push_char('\n')?,
                _ => {}
            },
            Event::End(e) => {
                if depth == value_depth {
                    value_depth = -1;
                }
                if depth == phonetic_depth {
                    phonetic_depth = -1;
                }
                match e.local_name().as_ref() {
                    "c" if depth == cell_depth => {
                        let value = match (cell_type.as_str(), cell_value.as_str()) {
                            ("s", index) => index.trim().parse::<usize>().ok()
                                .and_then(|i| strings.get(i)).map(String::as_str)
                                .ok_or_else(|| ContentReadError::InvalidData(
                                    t!("A planilha contém uma referência inválida a texto compartilhado.", "The spreadsheet contains an invalid reference to a shared string.").to_owned(),
                                ))?,
                            ("b", "1") => "TRUE",
                            ("b", "0") => "FALSE",
                            (_, value) => value,
                        };
                        destination.push_str(value)?;
                        destination.push_char('\t')?;
                        cell_depth = -1;
                    }
                    "row" if data_depth >= 0 => destination.push_char('\n')?,
                    "sheetData" if depth == data_depth => data_depth = -1,
                    _ => {}
                }
            }
            _ if cell_depth >= 0 && value_depth >= 0 => {
                cell_value.push_str(&xml_text(event, version)?)
            }
            _ => {}
        }
        Ok(())
    })
}
