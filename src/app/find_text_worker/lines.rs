//! Separação do texto em linhas, busca do termo e montagem das prévias.
use super::FindTextContentWorker;
use crate::app::content_reader::ContentReadError;
use crate::core::models::ContentMatchLine;
use crate::core::operation_progress::CancelToken;
use crate::core::search_query::{
    MAX_PREVIEW_CHARACTERS, MAX_PREVIEW_LINES, PREVIEW_CONTEXT, count_line_breaks, preview_line,
    preview_range, suffix_start,
};

/// Corpo de uma prévia cuja linha atravessa blocos. O limite inclui as reticências.
#[derive(Default)]
pub(super) struct PendingPreview {
    body: String,
    chars: usize,
    leading: bool,
    trailing: bool,
}

impl PendingPreview {
    fn append(&mut self, segment: &str) {
        if self.trailing {
            return;
        }
        let capacity = MAX_PREVIEW_CHARACTERS - self.chars - usize::from(self.leading);
        let mut chars = segment.chars();
        for ch in chars.by_ref().take(capacity) {
            self.body.push(ch);
            self.chars += 1;
        }
        if chars.next().is_some() {
            self.body.pop();
            self.trailing = true;
        }
    }

    fn clear(&mut self) {
        self.body.clear();
        self.chars = 0;
        self.leading = false;
        self.trailing = false;
    }
}

impl FindTextContentWorker {
    pub(super) fn process_characters(
        &mut self,
        block: &str,
        checked_nul: bool,
        cancel: &CancelToken,
    ) -> Result<(), ContentReadError> {
        if cancel.is_cancelled() {
            return Err(ContentReadError::Cancelled);
        }
        if checked_nul {
            self.stats.observe_without_nul(block);
        } else {
            self.stats
                .observe(block)
                .ok_or(ContentReadError::BinaryFile)?;
        }
        if self.stats.clearly_binary() {
            return Err(ContentReadError::BinaryFile);
        }

        let mut slice = block;
        if self.skip_lf && !slice.is_empty() {
            self.skip_lf = false;
            slice = slice.strip_prefix('\n').unwrap_or(slice);
        }

        while !slice.is_empty() {
            if cancel.is_cancelled() {
                return Err(ContentReadError::Cancelled);
            }

            // Sem uma linha pendente, procure o primeiro acerto no bloco inteiro.
            let first_hit = if self.window.is_empty() && !self.matched {
                let Some((line, hit)) = self.skip_to_match(slice) else {
                    break;
                };
                slice = &slice[line..];
                Some(hit)
            } else {
                None
            };

            let bytes = slice.as_bytes();
            let Some(term) = memchr::memchr2(b'\r', b'\n', bytes) else {
                self.process_segment(slice);
                break;
            };
            if let Some((start, end)) = first_hit {
                self.record_complete_fast_line(&slice[..term], start, end);
            } else {
                self.process_segment(&slice[..term]);
                if !self.matched && self.whole_word && !self.window.is_empty() {
                    self.try_match_window(false);
                }
                self.complete_line();
            }

            slice = &slice[term + 1..];
            if bytes[term] == b'\r' {
                self.skip_lf = slice.is_empty();
                slice = slice.strip_prefix('\n').unwrap_or(slice);
            }
        }
        Ok(())
    }

    /// Pula as linhas anteriores ao primeiro acerto: devolve onde começa a linha dele e a posição
    /// do acerto nela. Sem acerto, conta as linhas e guarda a cauda.
    fn skip_to_match(&mut self, slice: &str) -> Option<(usize, (usize, usize))> {
        let bytes = slice.as_bytes();
        let Some((start, end)) = self
            .matcher
            .find_first_bounded(slice, 0, self.whole_word, false)
        else {
            if bytes.ends_with(b"\n") || bytes.ends_with(b"\r") {
                self.line_number += count_line_breaks(bytes);
                self.skip_lf = bytes.ends_with(b"\r");
            } else if let Some(last) = memchr::memrchr2(b'\r', b'\n', bytes) {
                self.line_number += count_line_breaks(&bytes[..=last]);
                self.keep_nonmatching_tail(&slice[last + 1..]);
            } else {
                self.keep_nonmatching_tail(slice);
            }
            return None;
        };
        let line = memchr::memrchr2(b'\r', b'\n', &bytes[..start]).map_or(0, |i| i + 1);
        if line != 0 {
            self.line_number += count_line_breaks(&bytes[..line]);
        }
        Some((line, (start - line, end - line)))
    }

    fn keep_nonmatching_tail(&mut self, tail: &str) {
        let start = suffix_start(tail, self.overlap_char_limit);
        self.preview.leading = start > 0;
        self.window.push_str(&tail[start..]);
    }

    fn record_complete_fast_line(&mut self, line: &str, hit_start: usize, hit_end: usize) {
        self.matching_lines += 1;
        self.line_number += 1;
        if self.lines.len() >= MAX_PREVIEW_LINES {
            self.truncated = true;
            return;
        }
        // Bytes upper-bound the character count. Common short lines need
        // neither a character walk nor a temporary preview or second scan.
        if hit_start <= PREVIEW_CONTEXT && line.len() <= MAX_PREVIEW_CHARACTERS {
            let mut matches = vec![(hit_start, hit_end)];
            self.matcher
                .append_matches(line, self.whole_word, hit_end, &mut matches);
            self.lines.push(ContentMatchLine {
                line_number: self.line_number - 1,
                text: line.to_owned(),
                matches,
            });
            return;
        }
        let range = preview_range(line, hit_start);
        let body = &line[range.clone()];
        let (lead, tail) = (range.start != 0, range.end < line.len());
        self.truncated |= lead || tail;
        let matches = self.matcher.find_all(body, self.whole_word);
        self.lines.push(preview_line(
            self.line_number - 1,
            body,
            lead,
            tail,
            matches,
        ));
    }

    fn process_segment(&mut self, segment: &str) {
        if segment.is_empty() {
            return;
        }
        if self.matched {
            if self.lines.len() < MAX_PREVIEW_LINES {
                self.preview.append(segment);
            }
            return;
        }
        self.window.push_str(segment);
        if !self.try_match_window(self.whole_word) {
            let start = suffix_start(&self.window, self.overlap_char_limit);
            if start != 0 {
                self.window.drain(..start);
                self.preview.leading = true;
            }
        }
    }

    pub(super) fn try_match_window(&mut self, defer_unterminated_end: bool) -> bool {
        // Um recorte não cria uma fronteira de palavra. Há pelo menos dois
        // caracteres de contexto além do termo, então o início já foi testado.
        let from = if self.whole_word && self.preview.leading {
            self.window.chars().next().map_or(0, char::len_utf8)
        } else {
            0
        };
        let Some((found_byte, _)) = self.matcher.find_first_bounded(
            &self.window,
            from,
            self.whole_word,
            defer_unterminated_end,
        ) else {
            return false;
        };

        self.matched = true;
        if self.lines.len() < MAX_PREVIEW_LINES {
            let start = suffix_start(&self.window[..found_byte], PREVIEW_CONTEXT);
            self.preview.leading |= start > 0;
            self.preview.append(&self.window[start..]);
        }
        self.window.clear();
        true
    }

    pub(super) fn complete_line(&mut self) {
        if self.matched {
            self.matching_lines += 1;
            if self.lines.len() < MAX_PREVIEW_LINES {
                let preview = &self.preview;
                self.truncated |= preview.leading || preview.trailing;
                let matches = self.matcher.find_all(&preview.body, self.whole_word);
                self.lines.push(preview_line(
                    self.line_number,
                    &preview.body,
                    preview.leading,
                    preview.trailing,
                    matches,
                ));
            } else {
                self.truncated = true;
            }
        }
        self.line_number += 1;
        self.reset_line();
    }

    pub(super) fn reset_line(&mut self) {
        self.window.clear();
        self.preview.clear();
        self.matched = false;
    }
}
