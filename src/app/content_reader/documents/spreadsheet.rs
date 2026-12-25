//! Células e textos compartilhados das planilhas.
use quick_xml::events::Event;
use std::io::Read;

use super::package::OfficePackage;
use super::xml::{Namespaces, visit_xml, xml_text};
use crate::app::content_reader::{ContentReadError, MAX_TEXT_CHARACTERS, TextContentBuffer};
use crate::core::operation_progress::CancelToken;

const NAMESPACES: Namespaces = (
    "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    "http://purl.oclc.org/ooxml/spreadsheetml/main",
);

/// O texto das células, uma linha por linha da planilha.
pub(super) fn read_spreadsheet(
    package: &OfficePackage,
    output: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let shared_strings = match package.find("xl/sharedStrings.xml") {
        Some(part) => read_shared_strings(package.read(part)?, cancel)?,
        None => Vec::new(),
    };
    let sheets = package.numbered("xl/worksheets/sheet");
    if sheets.is_empty() {
        return Err(ContentReadError::InvalidData(
            t!(
                "A planilha não contém páginas XML compatíveis.",
                "The spreadsheet does not contain compatible XML sheets."
            )
            .to_string(),
        ));
    }
    for part in sheets {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        extract_sheet(package.read(part)?, &shared_strings, output, cancel)?;
        output.push_char('\n')?;
    }
    Ok(())
}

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
    visit_xml(source, NAMESPACES, cancel, |event, depth, version| {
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
    visit_xml(source, NAMESPACES, cancel, |event, depth, version| {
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
