//! Tela de resultados e lista exportada.
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tempfile::TempDir;

use gt_files::app::export::export_search_results;
use gt_files::app::search_service::{FileSearchProgress, FileSearchService};
use gt_files::core::models::{
    ContentMatchLine, ContentSearchSummary, ExplorerItem, SortColumn, format_elapsed_precise,
    sort_indices,
};
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentSearchMode, SearchRequest};
use gt_files::core::search_results::{
    MAX_DISPLAY_BYTES, ResultRow, ResultRows, visit_ftf_line_segments,
};

#[test]
fn elapsed_time_shows_milliseconds() {
    assert_eq!(format_elapsed_precise(Duration::ZERO), "00:00:00.000");
    assert_eq!(
        format_elapsed_precise(Duration::from_millis(142)),
        "00:00:00.142"
    );
    assert_eq!(
        format_elapsed_precise(Duration::from_secs(3723) + Duration::from_millis(456)),
        "01:02:03.456"
    );
}

#[test]
fn search_reports_progress_and_elapsed_time() {
    let tmp = TempDir::new().unwrap();
    let p1 = tmp.path().join("alpha.txt");
    let p2 = tmp.path().join("beta.txt");
    fs::write(&p1, "linha 1 <xml>\nAção & AÇÃO\n").unwrap();
    fs::write(&p2, "outra linha\n").unwrap();

    let progress_seen = Arc::new(AtomicBool::new(false));
    let ps = Arc::clone(&progress_seen);
    let res = FileSearchService::search(
        tmp.path(),
        &SearchRequest {
            contents_query: "ação".into(),
            contents_mode: ContentSearchMode::Literal,
            ..Default::default()
        },
        CancelToken::new(),
        Some(move |p: FileSearchProgress| {
            let _ = p.elapsed;
            ps.store(true, Ordering::Relaxed);
        }),
    )
    .unwrap();
    assert!(progress_seen.load(Ordering::Relaxed));
    assert_eq!(res.files.len(), 1);
    assert!(res.elapsed >= Duration::ZERO);
}

#[test]
fn highlights_follow_the_text_of_the_line() {
    let text = "Ação & <AÇÃO> 🚀";
    let start_a = text.find("Ação").unwrap();
    let start_b = text.find("AÇÃO").unwrap();
    let mut segs: Vec<(String, bool)> = Vec::new();
    visit_ftf_line_segments(
        42,
        text,
        &[
            (start_a, start_a + "Ação".len()),
            (start_b, start_b + "AÇÃO".len()),
        ],
        |s, hl| segs.push((s.to_owned(), hl)),
    );
    assert_eq!(segs[0].0, "    Linha 42: ");
    assert!(segs.iter().any(|(s, hl)| *hl && s == "AÇÃO"));
    assert!(segs.iter().any(|(s, hl)| *hl && s == "Ação"));
}

#[test]
fn long_line_is_shortened_around_the_highlight() {
    let prefix = "áéíóú".repeat(600);
    let suffix = "çãõ".repeat(600);
    let long_text = format!("{prefix}ALVO{suffix}");
    assert!(long_text.len() > MAX_DISPLAY_BYTES);
    let m_pos = long_text.find("ALVO").unwrap();
    let mut long_segs: Vec<(String, bool)> = Vec::new();
    visit_ftf_line_segments(7, &long_text, &[(m_pos, m_pos + 4)], |s, hl| {
        long_segs.push((s.to_owned(), hl))
    });
    assert!(long_segs.iter().any(|(s, hl)| *hl && s == "ALVO"));
    let joined: String = long_segs.iter().map(|(s, _)| s.as_str()).collect();
    assert!(joined.contains("Linha 7: …"));
    assert!(joined.ends_with('…'));
}

#[test]
fn rows_are_a_header_the_lines_and_a_blank() {
    let tmp = TempDir::new().unwrap();
    let p1 = tmp.path().join("alpha.txt");
    let p2 = tmp.path().join("beta.txt");
    fs::write(&p1, "linha 1 <xml>\nAção & AÇÃO\n").unwrap();
    fs::write(&p2, "outra linha\n").unwrap();

    let mut it1 = ExplorerItem::from_path(&p1).unwrap();
    it1.content_matches = Some(ContentSearchSummary {
        matching_lines: 2,
        lines: vec![
            ContentMatchLine {
                line_number: 1,
                text: "u1".into(),
                matches: vec![],
            },
            ContentMatchLine {
                line_number: 2,
                text: "u2".into(),
                matches: vec![],
            },
        ],
        preview_truncated: false,
    });
    let it2 = ExplorerItem::from_path(&p2).unwrap();
    let items = [it1, it2];
    let rows = ResultRows::build(&items, &[0, 1], (SortColumn::Location, true));
    let view: Vec<_> = rows.window(&items, 0..rows.len()).collect();
    assert!(matches!(view[0], ResultRow::Header(it) if it.full_path == p1));
    assert!(matches!(view[1], ResultRow::Line(l) if l.line_number == 1));
    assert!(matches!(view[2], ResultRow::Line(l) if l.line_number == 2));
    assert!(matches!(view[3], ResultRow::Blank));
    assert!(matches!(view[4], ResultRow::Header(it) if it.full_path == p2));
}

#[test]
fn export_brings_the_lines_or_only_the_list() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("nota.txt"),
        "Linha 1: NF-123456\nLinha 2: aprovada NF-654321\n",
    )
    .unwrap();
    let found = FileSearchService::search::<fn(_)>(
        root,
        &SearchRequest {
            contents_query: r"NF-[0-9]{6}".into(),
            contents_mode: ContentSearchMode::RegularExpression,
            ..Default::default()
        },
        CancelToken::new(),
        None,
    )
    .unwrap();
    let explorer_items: Vec<ExplorerItem> = found
        .files
        .iter()
        .map(|f| ExplorerItem {
            full_path: f.full_path.clone(),
            name: f.name.clone(),
            is_directory: false,
            is_symlink: false,
            created: f.created,
            modified: f.modified,
            accessed: None,
            extension: "TXT".into(),
            size: f.length,
            content_matches: f.content_matches.clone(),
        })
        .collect();
    let out_full = tmp.path().join("export_full.txt");
    let out_list = tmp.path().join("export_list.txt");
    export_search_results(&out_full, &explorer_items, true).unwrap();
    export_search_results(&out_list, &explorer_items, false).unwrap();

    let full_txt = fs::read_to_string(&out_full).unwrap();
    assert!(full_txt.contains("nota.txt"));
    assert!(full_txt.contains("\tLinha 1: "));
    let list_txt = fs::read_to_string(&out_list).unwrap();
    assert!(!list_txt.contains("\tLinha 1:"));
    assert!(list_txt.contains("nota.txt"));
}

#[test]
fn same_names_keep_one_order_whatever_was_found_first() {
    let paths = ["/x/a/mod.rs", "/x/a-b/mod.rs", "/x/B/mod.rs"].map(std::path::PathBuf::from);
    let meta = fs::symlink_metadata(std::env::current_exe().unwrap()).unwrap();
    let mut items = paths.map(|path| ExplorerItem {
        is_directory: false,
        ..ExplorerItem::from_metadata(path, "mod.rs".into(), &meta)
    });
    for column in [
        SortColumn::Name,
        SortColumn::Size,
        SortColumn::Extension,
        SortColumn::Location,
    ] {
        for turn in 0..3 {
            items.rotate_left(1);
            let mut order = [0, 1, 2];
            sort_indices(&items, &mut order, column, true);
            let places = order.map(|i| items[i].location());
            assert_eq!(places, ["/x/a", "/x/a-b", "/x/B"], "{column:?}, {turn}");
        }
    }
    let short = |root: &str| items[1].location_from(std::path::Path::new(root));
    assert_eq!(short("/x"), "x/a-b");
    assert_eq!(short("/x/a-b"), "a-b");
    assert_eq!(short("/"), "/x/a-b");
    assert_eq!(short("/outra/pasta"), "/x/a-b");
}
