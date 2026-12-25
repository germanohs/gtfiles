//! Extração de texto em PDF e nas partes XML de documentos Office.
mod package;
mod spreadsheet;
mod xml;

use quick_xml::events::Event;
use std::io::Read;
use std::path::Path;

use self::package::OfficePackage;
use self::spreadsheet::read_spreadsheet;
use self::xml::{Namespaces, visit_xml, xml_text};
use super::{ContentReadError, MAX_TEXT_CHARACTERS, TextContentBuffer};
use crate::core::binary_filter::DocumentKind;
use crate::core::operation_progress::CancelToken;
use crate::platform::PdfExtractError;
use crate::platform::tools::extract_pdf_text;

const WORD: Namespaces = (
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "http://purl.oclc.org/ooxml/wordprocessingml/main",
);
const DRAWING: Namespaces = (
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
);

pub(super) fn read_pdf(path: &Path, cancel: &CancelToken) -> Result<String, ContentReadError> {
    extract_pdf_text(path, cancel, MAX_TEXT_CHARACTERS).map_err(|err| match err {
        PdfExtractError::Cancelled => ContentReadError::Cancelled,
        PdfExtractError::NotSupported(msg) => ContentReadError::NotSupported(msg),
        PdfExtractError::Io(io_err) => ContentReadError::Io(io_err),
    })
}

pub(super) fn read_office_xml(
    path: &Path,
    kind: DocumentKind,
    cancel: &CancelToken,
) -> Result<String, ContentReadError> {
    if cancel.is_cancelled() {
        return Err(ContentReadError::Cancelled);
    }
    let package = OfficePackage::open(path)?;
    let mut output = TextContentBuffer::new();
    match kind {
        DocumentKind::Word => read_word(&package, &mut output, cancel)?,
        DocumentKind::Excel => read_spreadsheet(&package, &mut output, cancel)?,
        _ => read_presentation(&package, &mut output, cancel)?,
    }
    if cancel.is_cancelled() {
        return Err(ContentReadError::Cancelled);
    }
    Ok(output.into_string())
}

/// O corpo e depois cabeçalhos, rodapés, comentários e notas.
fn read_word(
    package: &OfficePackage,
    output: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let Some(document) = package.find("word/document.xml") else {
        return Err(ContentReadError::InvalidData(
            t!(
                "O documento Word não contém a parte principal esperada.",
                "The Word document does not contain the expected main part."
            )
            .to_string(),
        ));
    };
    extract_paragraphs(package.read(document)?, WORD, true, output, cancel)?;
    let notes = [
        "word/comments.xml",
        "word/endnotes.xml",
        "word/footnotes.xml",
    ];
    let supplements = package
        .numbered("word/header")
        .into_iter()
        .chain(package.numbered("word/footer"))
        .chain(notes.into_iter().filter_map(|name| package.find(name)));
    for part in supplements {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        output.push_char('\n')?;
        extract_paragraphs(package.read(part)?, WORD, true, output, cancel)?;
    }
    Ok(())
}

/// Os slides e depois as anotações do apresentador.
fn read_presentation(
    package: &OfficePackage,
    output: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let slides = package.numbered("ppt/slides/slide");
    if slides.is_empty() {
        return Err(ContentReadError::InvalidData(
            t!(
                "A apresentação não contém slides XML compatíveis.",
                "The presentation does not contain compatible XML slides."
            )
            .to_string(),
        ));
    }
    let notes = package.numbered("ppt/notesSlides/notesSlide");
    for part in slides.into_iter().chain(notes) {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        extract_paragraphs(package.read(part)?, DRAWING, false, output, cancel)?;
        output.push_char('\n')?;
    }
    Ok(())
}

fn extract_paragraphs(
    source: impl Read,
    namespaces: Namespaces,
    word: bool,
    destination: &mut TextContentBuffer,
    cancel: &CancelToken,
) -> Result<(), ContentReadError> {
    let mut text_depth = -1;
    visit_xml(source, namespaces, cancel, |event, depth, version| {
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
    })
}
