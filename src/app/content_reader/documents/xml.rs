//! Leitura em sequência das partes XML, sem montar uma árvore na memória.
use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesRef, Event};
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use std::borrow::Cow;
use std::io::{BufReader, Read};

use crate::app::content_reader::{ContentReadError, MAX_TEXT_CHARACTERS};
use crate::core::operation_progress::CancelToken;

/// O mesmo vocabulário nas duas variantes do formato: transitória e estrita.
pub(super) type Namespaces = (&'static str, &'static str);

const MAX_XML_BYTES: u64 = (MAX_TEXT_CHARACTERS as u64) * 8;

/// Regras comuns às partes XML do Office. Mantém a profundidade de todos os
/// elementos, inclusive os de outros namespaces, sem montar uma árvore na memória.
pub(super) fn visit_xml(
    source: impl Read,
    namespaces: Namespaces,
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
        let expected = matches_ns(ns, namespaces);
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

pub(super) fn xml_text(
    event: Event<'_>,
    version: XmlVersion,
) -> Result<Cow<'_, str>, ContentReadError> {
    match event {
        Event::Text(text) => Ok(text.xml_content(version)),
        Event::CData(text) => Ok(text.xml_content(version)),
        Event::GeneralRef(e) => resolve_general_ref(&e),
        _ => Ok(Cow::Borrowed("")),
    }
}

fn matches_ns(ns: ResolveResult<'_>, (transitional, strict): Namespaces) -> bool {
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

fn xml_err() -> ContentReadError {
    ContentReadError::InvalidData(
        t!("O documento Office contém XML inválido, DTD proibido ou uma parte XML acima do limite de leitura.", "The Office document contains invalid XML, a forbidden DTD or an XML part above the read limit.")
            .to_string(),
    )
}
