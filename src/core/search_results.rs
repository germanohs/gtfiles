//! Linhas do painel de resultados e recorte dos trechos encontrados.
use crate::core::models::{
    ContentMatchLine, ExplorerItem, SortColumn, push_grouped_u64, sort_indices,
};

/// Logical rows in their own order, independent of the Explorer's current sort.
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
    pub fn build(
        items: &[ExplorerItem],
        visible: &[usize],
        (column, ascending): (SortColumn, bool),
    ) -> Self {
        let mut files = visible.to_vec();
        sort_indices(items, &mut files, column, ascending);
        let mut groups: Vec<_> = files.into_iter().map(|item| (0, item)).collect();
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

    /// Os arquivos, como índices em `all_items`, na ordem da lista.
    pub fn files(&self) -> impl Iterator<Item = usize> + '_ {
        self.groups.iter().map(|&(_, item)| item)
    }

    /// O arquivo do cabeçalho em `row`; `None` nas linhas de texto e nos espaços.
    pub fn file_at(&self, row: usize) -> Option<usize> {
        let at = self.groups.binary_search_by_key(&row, |&(start, _)| start);
        at.ok().map(|at| self.groups[at].1)
    }

    pub fn row_of(&self, file: usize) -> Option<usize> {
        let found = self.groups.iter().find(|&&(_, item)| item == file);
        found.map(|&(row, _)| row)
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

/// Emit borrowed slices directly to the renderer with UTF-8-safe clipping and match ordering.
pub fn visit_ftf_line_segments(
    line_number: u64,
    text: &str,
    matches: &[(usize, usize)],
    mut emit: impl FnMut(&str, bool),
) {
    let mut prefix = String::with_capacity(32);
    prefix.push_str(t!("    Linha ", "    Line "));
    push_grouped_u64(&mut prefix, line_number);
    prefix.push_str(": ");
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

#[cfg(test)]
mod virtual_rows {
    use super::*;
    use crate::core::models::ContentSearchSummary;

    #[test]
    fn borrowed_segments_clip_utf8_and_overlapping_matches() {
        let prefix = "á".repeat(MAX_DISPLAY_BYTES);
        let start = prefix.len();
        let text = format!("{prefix}ação{prefix}");
        let mut shown = String::new();
        let mut marked = String::new();
        visit_ftf_line_segments(
            12,
            &text,
            &[(start, start + 4), (start + 3, start + 6)],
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

    const BY_PATH: (SortColumn, bool) = (SortColumn::Location, true);

    #[test]
    fn the_order_moves_each_file_with_its_lines() {
        let mut items = [item("a.p", 1), item("b.p", 0), item("c.p", 2)];
        for (item, size) in items.iter_mut().zip([20, 30, 10]) {
            item.size = size;
        }
        let rows = ResultRows::build(&items, &[0, 1, 2], (SortColumn::Size, false));
        assert_eq!(rows.files().collect::<Vec<_>>(), [1, 0, 2]);
        // b.p e espaço, a.p com uma linha e espaço, c.p.
        assert_eq!(
            [0, 1, 2].map(|file| rows.row_of(file)),
            [Some(2), Some(0), Some(5)]
        );
        assert_eq!(rows.file_at(2), Some(0));
        assert_eq!((rows.file_at(1), rows.file_at(3)), (None, None));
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
    fn every_scroll_position_matches_the_expected_layout() {
        let items = [
            item("z.p", 0),
            item("Alpha.p", 2),
            item("a.p", 1),
            item("hidden.p", 7),
        ];
        let visible = [0, 2, 1];
        let rows = ResultRows::build(&items, &visible, BY_PATH);
        // Expected order (case-insensitive by folder, then name): a.p (1 line), Blank, Alpha.p (2 lines), Blank, z.p (0 lines)
        let expected: Vec<&str> =
            vec!["H:a.p", "L:1", "B", "H:Alpha.p", "L:1", "L:2", "B", "H:z.p"];
        assert_eq!(rows.len(), expected.len());
        for start in 0..=expected.len() {
            let view: Vec<String> = rows
                .window(&items, start..start + 4)
                .map(|r| match r {
                    ResultRow::Header(it) => format!("H:{}", it.name),
                    ResultRow::Line(l) => format!("L:{}", l.line_number),
                    ResultRow::Blank => "B".to_string(),
                })
                .collect();
            let slice = &expected[start..expected.len().min(start + 4)];
            assert_eq!(view, slice, "wrong row at viewport {start}");
        }
    }

    #[test]
    fn empty_search_and_last_page() {
        let empty = ResultRows::build(&[], &[], BY_PATH);
        assert_eq!(empty.window(&[], 0..10).count(), 0);
        let items: Vec<_> = (0..5000)
            .rev()
            .map(|i| item(&format!("{i:05}.p"), 2))
            .collect();
        let rows = ResultRows::build(&items, &(0..items.len()).collect::<Vec<_>>(), BY_PATH);
        assert_eq!(rows.len(), 19999);
        let mut end = rows.window(&items, 19996..20005);
        assert!(matches!(end.next(),Some(ResultRow::Header(f)) if f.name=="04999.p"));
        assert!(matches!(end.nth(1),Some(ResultRow::Line(l)) if l.line_number==2));
        assert!(end.next().is_none());
    }
}
