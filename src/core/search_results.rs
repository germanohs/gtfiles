use crate::core::models::{compare_ci, format_integer, ContentSearchSummary};
use std::path::PathBuf;

pub const MAX_DISPLAY_BYTES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchResultRow {
    FileHeader {
        full_path: PathBuf,
        display: String,
        match_lines: u64,
        shown_lines: usize,
        preview_truncated: bool,
    },
    MatchLine {
        full_path: PathBuf,
        line_number: u64,
        text: String,
        matches: Vec<(usize, usize)>,
    },
    Blank,
}

impl SearchResultRow {
    pub fn file_path(&self) -> Option<&PathBuf> {
        match self {
            Self::FileHeader { full_path, .. } | Self::MatchLine { full_path, .. } => {
                Some(full_path)
            }
            Self::Blank => None,
        }
    }
}

/// UI-agnostic highlighted text segment used by GTK4 (Pango) and any future UI frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightedSegment {
    pub text: String,
    pub highlighted: bool,
}

/// Computes UTF-8-safe windowed highlight segments for a `FindTextInFiles2`-style match line.
pub fn build_ftf_line_segments(
    line_number: u64,
    text: &str,
    matches: &[(usize, usize)],
) -> Vec<HighlightedSegment> {
    let prefix = tf!("    Linha {}: ", "    Line {}: ", format_integer(line_number));
    let mut segments = vec![HighlightedSegment {
        text: prefix,
        highlighted: false,
    }];

    let (win_start, win_end) = if text.len() <= MAX_DISPLAY_BYTES {
        (0, text.len())
    } else {
        let anchor = matches.first().map_or(0, |&(s, _)| s.min(text.len()));
        let half = MAX_DISPLAY_BYTES / 2;
        let start = text.floor_char_boundary(anchor.saturating_sub(half));
        let end = text
            .floor_char_boundary((start + MAX_DISPLAY_BYTES).min(text.len()))
            .max(start);
        (start, end)
    };

    if win_start > 0 {
        segments.push(HighlightedSegment {
            text: "…".to_string(),
            highlighted: false,
        });
    }

    let mut cursor = win_start;
    for &(m_start, m_end) in matches {
        if m_end <= win_start {
            continue;
        }
        if m_start >= win_end {
            break;
        }

        let seg_start = text.floor_char_boundary(m_start.max(cursor).min(win_end));
        let seg_end = text.floor_char_boundary(m_end.min(win_end));
        if seg_end <= seg_start {
            continue;
        }

        if seg_start > cursor
            && let Some(slice) = text.get(cursor..seg_start)
        {
            segments.push(HighlightedSegment {
                text: slice.to_string(),
                highlighted: false,
            });
        }
        if let Some(slice) = text.get(seg_start..seg_end) {
            segments.push(HighlightedSegment {
                text: slice.to_string(),
                highlighted: true,
            });
        }
        cursor = seg_end;
    }

    if cursor < win_end
        && let Some(slice) = text.get(cursor..win_end)
    {
        segments.push(HighlightedSegment {
            text: slice.to_string(),
            highlighted: false,
        });
    }

    if win_end < text.len() {
        segments.push(HighlightedSegment {
            text: "…".to_string(),
            highlighted: false,
        });
    }

    segments
}

/// Flattens a slice of `(full_path, content_matches)` entries into virtualizable `SearchResultRow`s.
pub fn flatten_search_result_rows(
    entries: &[(PathBuf, Option<ContentSearchSummary>)],
) -> Vec<SearchResultRow> {
    let mut sorted: Vec<&(PathBuf, Option<ContentSearchSummary>)> = entries.iter().collect();
    sorted.sort_by(|a, b| compare_ci(&a.0.to_string_lossy(), &b.0.to_string_lossy()));

    let mut rows = Vec::with_capacity(sorted.len() * 3);
    for (idx, (full_path, summary)) in sorted.iter().enumerate() {
        if idx > 0 {
            rows.push(SearchResultRow::Blank);
        }
        let (match_lines, shown_lines, preview_truncated) = summary
            .as_ref()
            .map(|s| (s.matching_lines, s.lines.len(), s.preview_truncated))
            .unwrap_or((0, 0, false));
        rows.push(SearchResultRow::FileHeader {
            full_path: full_path.clone(),
            display: full_path.to_string_lossy().into_owned(),
            match_lines,
            shown_lines,
            preview_truncated,
        });
        if let Some(s) = summary {
            for line in &s.lines {
                rows.push(SearchResultRow::MatchLine {
                    full_path: full_path.clone(),
                    line_number: line.line_number,
                    text: line.text.clone(),
                    matches: line.matches.clone(),
                });
            }
        }
    }
    rows
}
