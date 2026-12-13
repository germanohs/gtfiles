use crate::core::models::{
    ContentMatchLine, ContentSearchSummary, ExplorerItem, compare_ci, format_integer,
};
use std::path::PathBuf;

/// Logical rows in path order, independent of the Explorer's current sort.
/// One offset per file, even when a file has hundreds of preview lines.
#[derive(Default)]
pub struct ResultRows {
    groups: Vec<(usize, usize)>, // (first row, index into all_items)
    len: usize,
}

pub enum ResultRow<'a> {
    Header(&'a ExplorerItem),
    Line(&'a ContentMatchLine),
    Blank,
}

impl ResultRows {
    pub fn build(items: &[ExplorerItem], visible: &[usize]) -> Self {
        use rayon::prelude::*;
        let mut groups: Vec<_> = visible.iter().map(|&item| (0, item)).collect();
        let by_path = |&(_, a): &(usize, usize), &(_, b): &(usize, usize)| {
            compare_ci(
                &items[a].full_path.to_string_lossy(),
                &items[b].full_path.to_string_lossy(),
            )
        };
        if groups.len() > 4096 {
            groups.par_sort_by(by_path);
        } else {
            groups.sort_by(by_path);
        }
        let mut len = 0;
        for (start, item) in &mut groups {
            *start = len;
            // Header, actual preview lines (not total hits), and one separator.
            len += 2 + items[*item]
                .content_matches
                .as_ref()
                .map_or(0, |s| s.lines.len());
        }
        Self {
            groups,
            len: len.saturating_sub(1),
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// One binary search per viewport. Subsequent rows just advance the cursor.
    pub fn window<'a>(
        &'a self,
        items: &'a [ExplorerItem],
        range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = ResultRow<'a>> + 'a {
        let mut group = self
            .groups
            .partition_point(|&(start, _)| start <= range.start)
            .saturating_sub(1);
        (range.start..range.end.min(self.len)).map(move |row| {
            if self
                .groups
                .get(group + 1)
                .is_some_and(|&(start, _)| start <= row)
            {
                group += 1;
            }
            let (start, index) = self.groups[group];
            let item = &items[index];
            if row == start {
                return ResultRow::Header(item);
            }
            match item
                .content_matches
                .as_ref()
                .and_then(|s| s.lines.get(row - start - 1))
            {
                Some(line) => ResultRow::Line(line),
                None => ResultRow::Blank,
            }
        })
    }
}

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
    let mut segments = Vec::new();
    visit_ftf_line_segments(line_number, text, matches, |part, highlighted| {
        segments.push(HighlightedSegment {
            text: part.to_owned(),
            highlighted,
        });
    });
    segments
}

/// Emit borrowed slices directly to the renderer. Keep the same UTF-8 boundaries,
/// clipping and match ordering as the owned API used by other callers.
pub(crate) fn visit_ftf_line_segments(
    line_number: u64,
    text: &str,
    matches: &[(usize, usize)],
    mut emit: impl FnMut(&str, bool),
) {
    let prefix = tf!(
        "    Linha {}: ",
        "    Line {}: ",
        format_integer(line_number)
    );
    emit(&prefix, false);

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
        emit("…", false);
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
            emit(slice, false);
        }
        if let Some(slice) = text.get(seg_start..seg_end) {
            emit(slice, true);
        }
        cursor = seg_end;
    }

    if cursor < win_end
        && let Some(slice) = text.get(cursor..win_end)
    {
        emit(slice, false);
    }

    if win_end < text.len() {
        emit("…", false);
    }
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

#[cfg(test)]
mod virtual_rows {
    use super::*;

    #[test]
    fn borrowed_segments_clip_utf8_and_overlapping_matches() {
        let prefix = "á".repeat(MAX_DISPLAY_BYTES);
        let start = prefix.len();
        let text = format!("{prefix}ação{prefix}");
        let mut shown = String::new();
        let mut marked = String::new();
        visit_ftf_line_segments(12, &text, &[(start, start + 4), (start + 3, start + 6)],
            |part, highlighted| {
                shown.push_str(part);
                if highlighted {
                    marked.push_str(part);
                }
            },
        );
        assert_eq!(marked, "ação");
        assert_eq!(shown.matches('…').count(), 2);
        assert!(shown.ends_with('…'));
    }

    fn item(path: &str, shown: usize) -> ExplorerItem {
        ExplorerItem {
            name: path.into(),
            full_path: path.into(),
            is_directory: false,
            is_symlink: false,
            created: None,
            modified: None,
            accessed: None,
            extension: String::new(),
            size: 0,
            content_matches: (shown > 0).then(|| ContentSearchSummary {
                matching_lines: 5000,
                preview_truncated: true,
                lines: (0..shown)
                    .map(|i| ContentMatchLine {
                        line_number: (i + 1) as u64,
                        text: format!("ação {i} no-undo"),
                        matches: vec![(0, 6)],
                    })
                    .collect(),
            }),
        }
    }

    #[test]
    fn every_scroll_position_matches_the_original_layout() {
        let items = [
            item("z.p", 0),
            item("Alpha.p", 2),
            item("a.p", 1),
            item("hidden.p", 7),
        ];
        let visible = [0, 2, 1];
        let entries: Vec<_> = visible
            .iter()
            .map(|&i: &usize| (items[i].full_path.clone(), items[i].content_matches.clone()))
            .collect();
        let old = flatten_search_result_rows(&entries);
        let rows = ResultRows::build(&items, &visible);
        assert_eq!(old.len(), rows.len());
        for start in 0..=old.len() {
            let view: Vec<_> = rows.window(&items, start..start + 4).collect();
            let expected = &old[start..old.len().min(start + 4)];
            assert_eq!(view.len(), expected.len());
            for (row, original) in view.into_iter().zip(expected) {
                match (row, original) {
                    (ResultRow::Header(item), SearchResultRow::FileHeader { full_path, .. }) => {
                        assert_eq!(&item.full_path, full_path)
                    }
                    (
                        ResultRow::Line(line),
                        SearchResultRow::MatchLine {
                            line_number,
                            text,
                            matches,
                            ..
                        },
                    ) => {
                        assert_eq!(&line.line_number, line_number);
                        assert_eq!(&line.text, text);
                        assert_eq!(&line.matches, matches);
                    }
                    (ResultRow::Blank, SearchResultRow::Blank) => {}
                    _ => panic!("wrong row at viewport {start}"),
                }
            }
        }
    }

    #[test]
    fn empty_search_and_last_page() {
        let empty = ResultRows::build(&[], &[]);
        assert_eq!(empty.window(&[], 0..10).count(), 0);
        let items: Vec<_> = (0..5000)
            .rev()
            .map(|i| item(&format!("{i:05}.p"), 2))
            .collect();
        let rows = ResultRows::build(&items, &(0..items.len()).collect::<Vec<_>>());
        assert_eq!(rows.len(), 19999);
        let mut end = rows.window(&items, 19996..20005);
        assert!(matches!(end.next(),Some(ResultRow::Header(f)) if f.name=="04999.p"));
        assert!(matches!(end.nth(1),Some(ResultRow::Line(l)) if l.line_number==2));
        assert!(end.next().is_none());
    }
}
