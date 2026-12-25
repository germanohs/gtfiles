//! Bounded-memory fast path for regexes proven independent of line separators.
use regex_syntax::hir::{Class, Hir, HirKind, Look};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::app::content_reader::{
    ContentReadError, READ_BUFFER_SIZE, ResolvedEncoding, resolve_encoding,
};
use crate::core::binary_filter::TextStats;
use crate::core::models::ContentSearchSummary;
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    CompiledSearchQuery, ContentEncoding, MAX_PREVIEW_LINES, count_line_breaks,
};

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
            // Linhas e blocos começam logo após `\n`: só `\A` e `\z` olham o arquivo inteiro.
            HirKind::Look(look) => !matches!(look, Look::Start | Look::End),
            _ => h.kind().subs().iter().all(safe),
        }
    }
    regex_syntax::ParserBuilder::new()
        .case_insensitive(!case)
        // Mesmos `m` e `R` de `compile_regex`: `^`/`$` por linha e `.` sem `\r`.
        .multi_line(true)
        .crlf(true)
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
    let mut stats = TextStats::default();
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
                resolve_encoding(&buf[..used.min(READ_BUFFER_SIZE)], encoding)?,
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
        stats.observe(text).ok_or(ContentReadError::BinaryFile)?;
        let remaining = MAX_PREVIEW_LINES - result.lines.len();
        if let Some(mut summary) = query.preview_if_matched_with_limit(text, remaining) {
            result.matching_lines += summary.matching_lines;
            for item in &mut summary.lines {
                item.line_number += line;
            }
            result.preview_truncated |= summary.preview_truncated;
            result.lines.extend(summary.lines);
        }
        line += count_line_breaks(text.as_bytes());
        buf.copy_within(end..used, 0);
        used -= end;
        if n == 0 {
            break;
        }
    }
    if stats.is_binary() {
        return Err(ContentReadError::BinaryFile);
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::line_local;

    #[test]
    fn line_anchors_word_boundaries_and_dot_are_line_local() {
        assert!(line_local(r"^import .*;$", true));
        assert!(line_local(r"\bfoo\b", false));
        assert!(!line_local(r"\Afoo", true));
        assert!(!line_local(r"foo\s+bar", true));
        assert!(!line_local("^$", true));
    }
}
