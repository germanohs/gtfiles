//! Contagem de linhas, recorte de prévias em limites UTF-8 e pesquisa em blocos de linhas.
use super::{
    CompiledSearchQuery, ContentMatcher, MAX_PREVIEW_CHARACTERS, MAX_PREVIEW_LINES,
    PREVIEW_CONTEXT, TermMatcher,
};
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use std::ops::Range;

/// CRLF é uma única quebra, assim como um CR ou LF isolado.
pub(crate) fn count_line_breaks(bytes: &[u8]) -> u64 {
    let lf = memchr::memchr_iter(b'\n', bytes).count();
    let cr = memchr::memchr_iter(b'\r', bytes)
        .filter(|&i| bytes.get(i + 1) != Some(&b'\n'))
        .count();
    (lf + cr) as u64
}

/// Índice em bytes dos últimos `count` caracteres, sem percorrer toda a linha.
pub(crate) fn suffix_start(text: &str, count: usize) -> usize {
    if count == 0 {
        return text.len();
    }
    if text.len() <= count {
        return 0;
    }
    let start = text.len() - count;
    if text.as_bytes()[start..].is_ascii() {
        return start;
    }
    text.char_indices()
        .rev()
        .nth(count - 1)
        .map_or(0, |(i, _)| i)
}

/// Mantém o contexto imediatamente anterior ao primeiro acerto. Examina apenas
/// os caracteres da prévia, mesmo quando a linha original tem vários MiB.
pub(crate) fn preview_range(line: &str, anchor: usize) -> Range<usize> {
    let start = suffix_start(&line[..anchor], PREVIEW_CONTEXT);
    let capacity = MAX_PREVIEW_CHARACTERS - usize::from(start > 0);
    let mut chars = line[start..].char_indices();
    let end = match chars.nth(capacity - 1) {
        Some((last, _)) if chars.next().is_some() => start + last,
        _ => line.len(),
    };
    start..end
}

/// Os intervalos são relativos ao corpo, antes de acrescentar as reticências.
pub(crate) fn preview_line(
    line_number: u64,
    body: &str,
    leading: bool,
    trailing: bool,
    mut matches: Vec<(usize, usize)>,
) -> ContentMatchLine {
    const DOTS: char = '…';
    let mut text = String::with_capacity(
        body.len() + DOTS.len_utf8() * (usize::from(leading) + usize::from(trailing)),
    );
    if leading {
        text.push(DOTS);
        for (start, end) in &mut matches {
            *start += DOTS.len_utf8();
            *end += DOTS.len_utf8();
        }
    }
    text.push_str(body);
    if trailing {
        text.push(DOTS);
    }
    ContentMatchLine {
        line_number,
        text,
        matches,
    }
}

pub(super) fn merge_spans(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    spans.retain(|&(s, e)| s < e);
    if spans.len() < 2 {
        return spans;
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
            continue;
        }
        merged.push((s, e));
    }
    merged
}

pub(super) fn build_preview_for_lines<F>(
    content: &str,
    max_lines: usize,
    mut eval_line: F,
) -> ContentSearchSummary
where
    F: FnMut(&str, bool) -> (bool, Vec<(usize, usize)>),
{
    let mut matching_lines = 0u64;
    let mut lines = Vec::new();
    let mut preview_truncated = false;
    let bytes = content.as_bytes();
    let mut pos = 0usize;
    let mut line_number = 1u64;

    while pos < bytes.len() {
        let (line_end, next_pos) = match memchr::memchr2(b'\r', b'\n', &bytes[pos..]) {
            Some(rel) => {
                let end = pos + rel;
                let mut np = end + 1;
                if bytes[end] == b'\r' && bytes.get(np) == Some(&b'\n') {
                    np += 1;
                }
                (end, np)
            }
            None => (bytes.len(), bytes.len()),
        };

        let line = &content[pos..line_end];
        let need_spans = lines.len() < max_lines;
        let (matched, mut spans) = eval_line(line, need_spans);
        if matched {
            matching_lines += 1;
            if need_spans {
                if line.len() <= MAX_PREVIEW_CHARACTERS
                    || line.chars().nth(MAX_PREVIEW_CHARACTERS).is_none()
                {
                    lines.push(ContentMatchLine {
                        line_number,
                        text: line.to_owned(),
                        matches: spans,
                    });
                } else {
                    let anchor = spans.first().map_or(0, |&(start, _)| start);
                    let range = preview_range(line, anchor);
                    spans.retain_mut(|(start, end)| {
                        *start = (*start).max(range.start) - range.start;
                        *end = (*end).min(range.end).saturating_sub(range.start);
                        *start < *end
                    });
                    // Uma linha de muitos MiB pode ter milhões de ocorrências fora do recorte.
                    spans.shrink_to_fit();
                    preview_truncated = true;
                    lines.push(preview_line(
                        line_number,
                        &line[range.clone()],
                        range.start > 0,
                        range.end < line.len(),
                        spans,
                    ));
                }
            } else {
                preview_truncated = true;
            }
        }
        line_number += 1;
        pos = next_pos;
    }

    ContentSearchSummary {
        matching_lines,
        lines,
        preview_truncated,
    }
}

/// Pesquisa em blocos que terminam em `\n`, sem o arquivo inteiro na memória. A booleana
/// marca os termos vistos e decide no fim; a prévia de cada bloco é colhida antes disso.
pub(crate) struct BlockSearch<'a> {
    query: &'a CompiledSearchQuery,
    /// Termos da booleana com `positive`, na ordem de `BooleanExpr::eval`.
    terms: Vec<(&'a TermMatcher, bool)>,
    seen: Vec<bool>,
    matched: bool,
    line: u64,
    summary: ContentSearchSummary,
}

impl<'a> BlockSearch<'a> {
    pub(crate) fn new(query: &'a CompiledSearchQuery) -> Self {
        let mut terms = Vec::new();
        // A OR de `or_scan` decide bloco a bloco, como a regex.
        if let ContentMatcher::Boolean(expr) = &query.content
            && query.or_scan.is_none()
        {
            expr.for_each_term(true, &mut |term, positive| terms.push((term, positive)));
        }
        Self {
            query,
            seen: vec![false; terms.len()],
            terms,
            matched: false,
            line: 0,
            summary: ContentSearchSummary {
                matching_lines: 0,
                lines: Vec::new(),
                preview_truncated: false,
            },
        }
    }

    /// Termos e regex de linha não cruzam a divisa, que fica logo após um `\n`.
    pub(crate) fn feed(&mut self, block: &str) {
        let hit = if self.terms.is_empty() {
            let hit = self.query.matches_content(block);
            self.matched |= hit;
            hit
        } else {
            // Sem termo positivo, a prévia avalia a expressão em cada linha.
            let mut hit = !self.terms.iter().any(|&(_, positive)| positive);
            for (&(term, positive), seen) in self.terms.iter().zip(&mut self.seen) {
                if !*seen || (positive && !hit) {
                    let found = term.is_match(block);
                    *seen |= found;
                    hit |= found && positive;
                }
            }
            hit
        };
        let remaining = MAX_PREVIEW_LINES - self.summary.lines.len();
        if hit && let Some(mut part) = self.query.extract_preview(block, remaining) {
            for item in &mut part.lines {
                item.line_number += self.line;
            }
            self.summary.matching_lines += part.matching_lines;
            self.summary.preview_truncated |= part.preview_truncated;
            self.summary.lines.extend(part.lines);
        }
        self.line += count_line_breaks(block.as_bytes());
    }

    pub(crate) fn finish(self) -> Option<ContentSearchSummary> {
        let matched = match &self.query.content {
            ContentMatcher::Boolean(expr) if !self.terms.is_empty() => {
                expr.eval(&mut self.seen.iter())
            }
            _ => self.matched,
        };
        matched.then_some(self.summary)
    }
}
