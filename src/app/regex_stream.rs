//! Bounded-memory fast path for regexes proven independent of line separators.
use crate::{
    content_reader::{ContentReadError, ResolvedEncoding, binary_file_error, resolve_encoding},
    models::ContentSearchSummary,
    operation_progress::CancelToken,
    search_query::{CompiledSearchQuery, ContentEncoding, MAX_PREVIEW_LINES},
};
use regex_syntax::hir::{Class, Hir, HirKind};
use std::{fs::File, io::Read, path::Path};

pub fn line_local(pattern: &str, case: bool) -> bool {
    fn safe(h: &Hir) -> bool {
        match h.kind() {
            HirKind::Literal(l) => !l.0.iter().any(|b| matches!(b, b'\r' | b'\n')),
            HirKind::Class(Class::Unicode(c)) => !c.iter().any(|r| {
                ['\r', '\n']
                    .iter()
                    .any(|v| r.start() <= *v && *v <= r.end())
            }),
            HirKind::Class(Class::Bytes(c)) => !c
                .iter()
                .any(|r| b"\r\n".iter().any(|v| r.start() <= *v && *v <= r.end())),
            HirKind::Look(_) => false,
            _ => h.kind().subs().iter().all(safe),
        }
    }
    regex_syntax::ParserBuilder::new()
        .case_insensitive(!case)
        .build()
        .parse(pattern)
        .is_ok_and(|h| h.properties().minimum_len().is_some_and(|n| n > 0) && safe(&h))
}

/// None requests the original decoder (BOM, legacy encoding, long line or split UTF-8).
pub fn scan(
    path: &Path,
    encoding: ContentEncoding,
    query: &CompiledSearchQuery,
    cancel: &CancelToken,
    buf: &mut Vec<u8>,
) -> Result<Option<ContentSearchSummary>, ContentReadError> {
    let mut f = File::open(path)?;
    buf.resize(256 * 1024, 0);
    let mut used = 0;
    let mut line = 0;
    let mut chars = 0;
    let mut controls = 0;
    let mut result = ContentSearchSummary {
        matching_lines: 0,
        lines: Vec::new(),
        preview_truncated: false,
    };
    loop {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        let n = f.read(&mut buf[used..])?;
        if n == 0 && used == 0 {
            break;
        }
        used += n;
        if line == 0
            && !matches!(
                resolve_encoding(&buf[..used.min(65536)], encoding)?,
                (ResolvedEncoding::Utf8, 0)
            )
        {
            return Ok(None);
        }
        let end = if n == 0 {
            used
        } else if let Some(i) = memchr::memrchr(b'\n', &buf[..used]) {
            i + 1
        } else if used == buf.len() {
            return Ok(None);
        } else {
            continue;
        };
        let Ok(text) = simdutf8::basic::from_utf8(&buf[..end]) else {
            return Ok(None);
        };
        if memchr::memchr(0, text.as_bytes()).is_some() {
            return Err(binary_file_error());
        }
        let (nc, ctrl) = crate::binary_filter::count_disallowed_utf8_controls(text);
        chars += nc;
        controls += ctrl;
        if let Some(mut summary) = query.preview_if_matched(text) {
            result.matching_lines += summary.matching_lines;
            for item in &mut summary.lines {
                item.line_number += line;
            }
            result.preview_truncated |= summary.preview_truncated
                || summary.lines.len() + result.lines.len() > MAX_PREVIEW_LINES;
            result.lines.extend(
                summary
                    .lines
                    .into_iter()
                    .take(MAX_PREVIEW_LINES - result.lines.len()),
            );
        }
        line += memchr::memchr_iter(b'\n', text.as_bytes()).count() as u64;
        for i in memchr::memchr_iter(b'\r', text.as_bytes()) {
            if text.as_bytes().get(i + 1) != Some(&b'\n') {
                line += 1
            }
        }
        buf.copy_within(end..used, 0);
        used -= end;
        if n == 0 {
            break;
        }
    }
    if controls * 100 > chars {
        return Err(binary_file_error());
    }
    Ok(Some(result))
}
