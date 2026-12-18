use gt_files::{
    controller::{EventOutcome, ExplorerController},
    operation_progress::CancelToken,
    search_query::{CompiledSearchQuery, ContentSearchMode, SearchRequest},
    search_service::FileSearchService,
};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
fn wait(c: &mut ExplorerController) -> EventOutcome {
    let t = Instant::now();
    loop {
        let (_, out) = c.poll_events();
        if out.directory_loaded {
            return out;
        }
        assert!(t.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(2));
    }
}
#[test]
fn relative_path_and_failed_history_do_not_skip_an_extra_folder() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("A");
    let b = temp.path().join("B");
    let c = temp.path().join("C");
    for p in [&a, &b, &c] {
        fs::create_dir(p).unwrap()
    }
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(temp.path().to_owned(), false);
    wait(&mut ctrl);
    ctrl.navigate_address("C");
    wait(&mut ctrl);
    assert_eq!(ctrl.state.current_path, c);
    ctrl.state.back_stack = vec![a.clone(), b.clone()];
    fs::remove_dir(b).unwrap();
    ctrl.go_back();
    assert!(wait(&mut ctrl).load_failed.is_some());
    assert!(ctrl.revert_failed_navigation());
    wait(&mut ctrl);
    assert_eq!(ctrl.state.current_path, c);
    assert!(ctrl.state.forward_stack.is_empty());
    ctrl.go_back();
    wait(&mut ctrl);
    assert_eq!(ctrl.state.current_path, a);
    ctrl.go_forward();
    wait(&mut ctrl);
    assert_eq!(ctrl.state.current_path, c);
    ctrl.reload();
    wait(&mut ctrl);
    assert!(!ctrl.revert_failed_navigation());
}
#[test]
fn streaming_regex_matches_whole_text_with_mixed_newlines() {
    let temp = tempfile::tempdir().unwrap();
    let mut text = String::new();
    for i in 0..85000 {
        text.push_str(if i % 217 == 0 {
            "x[123] é\r\n"
        } else {
            "abc texto teste\r\n"
        });
        if i % 129 == 0 {
            text.push_str("foo\rbar\n")
        }
    }
    fs::write(temp.path().join("large.p"), &text).unwrap();
    for pattern in [r"x\[[0-9]+\]", r"foo\rbar", r"^abc", r"texto.*teste"] {
        let req = SearchRequest {
            contents_query: pattern.into(),
            contents_mode: ContentSearchMode::RegularExpression,
            content_workers: 2,
            ..Default::default()
        };
        let query = CompiledSearchQuery::compile(&req).unwrap();
        let r = FileSearchService::search::<fn(_)>(temp.path(), &req, CancelToken::new(), None)
            .unwrap();
        assert_eq!(r.errors, 0);
        assert_eq!(r.files.len(), usize::from(query.matches_content(&text)));
        if !r.files.is_empty() {
            assert_eq!(
                r.files[0].content_matches,
                query.extract_content_preview(&text)
            )
        }
    }
}
#[test]
fn boolean_or_preserves_case_and_word_semantics() {
    let mut req = SearchRequest {
        contents_query: "alpha OR beta OR gamma".into(),
        contents_mode: ContentSearchMode::Boolean,
        match_case: true,
        ..Default::default()
    };
    let q = CompiledSearchQuery::compile(&req).unwrap();
    assert!(q.matches_content("xgamma"));
    assert!(!q.matches_content("BETA"));
    req.whole_word = true;
    assert!(
        !CompiledSearchQuery::compile(&req)
            .unwrap()
            .matches_content("xgamma")
    );
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn watch_detects_external_create() {
    let temp = tempfile::tempdir().unwrap();
    let mut w =
        gt_files::app::dir_cache::Watch::start(temp.path()).expect("watch on temporary directory");
    assert!(!w.changed());
    fs::write(temp.path().join("x"), b"x").unwrap();
    assert!(w.changed());
}

#[test]
fn decoder_handles_all_split_points_and_rejects_truncation() {
    use gt_files::content_reader::{ResolvedEncoding::*, StrictStreamDecoder};
    let text = "Aç😀漢字\r\nó🙂";
    for (encoding, bytes) in [
        (Utf8, text.as_bytes().to_vec()),
        (
            Utf16Le,
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ),
        (
            Utf16Be,
            text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        ),
        (
            Utf32Le,
            text.chars()
                .flat_map(|c| (c as u32).to_le_bytes())
                .collect(),
        ),
        (
            Utf32Be,
            text.chars()
                .flat_map(|c| (c as u32).to_be_bytes())
                .collect(),
        ),
    ] {
        for a in 0..=bytes.len() {
            for b in a..=bytes.len() {
                let mut decoder = StrictStreamDecoder::new(encoding);
                let mut out = String::new();
                decoder.decode_chunk(&bytes[..a], false, &mut out).unwrap();
                decoder.decode_chunk(&bytes[a..b], false, &mut out).unwrap();
                decoder.decode_chunk(&bytes[b..], true, &mut out).unwrap();
                assert_eq!(out, text, "{encoding:?} {a} {b}");
                assert!(decoder.has_no_carry());
            }
        }
        for width in 1..=4 {
            let mut decoder = StrictStreamDecoder::new(encoding);
            let mut out = String::new();
            for chunk in bytes[..bytes.len() - 1].chunks(width) {
                decoder.decode_chunk(chunk, false, &mut out).unwrap();
            }
            assert!(!decoder.has_no_carry());
            assert!(decoder.decode_chunk(&[], true, &mut out).is_err());
        }
    }
    for (encoding, invalid) in [
        (Utf16Le, [0, 0xd8, 0x41, 0]),
        (Utf16Be, [0xdc, 0, 0, 0x41]),
        (Utf32Le, [0, 0xd8, 0, 0]),
        (Utf32Be, [0, 0x11, 0, 0]),
    ] {
        for split in 0..=invalid.len() {
            let mut decoder = StrictStreamDecoder::new(encoding);
            let mut out = String::new();
            let result = decoder
                .decode_chunk(&invalid[..split], false, &mut out)
                .and_then(|_| decoder.decode_chunk(&invalid[split..], true, &mut out));
            assert!(result.is_err(), "{encoding:?} {split}");
        }
    }
}

#[test]
fn controller_keeps_filter_and_order_on_reload_and_recursive_search() {
    use gt_files::models::SortColumn;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "one").unwrap();
    fs::write(root.join("z.txt"), "two").unwrap();
    fs::write(root.join("sub/m.txt"), "one").unwrap();
    fs::write(root.join("b.bin"), "other").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.state.settings.search_subfolders = false;
    ctrl.navigate(root.clone(), false);
    ctrl.set_search_text("*.txt".into());
    ctrl.set_sort(SortColumn::Name, false);
    wait(&mut ctrl);
    let names = |ctrl: &ExplorerController| {
        ctrl.state
            .visible
            .iter()
            .map(|&i| ctrl.state.all_items[i].name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&ctrl), ["z.txt", "a.txt"]);
    assert_eq!(ctrl.state.visible_bytes, 6);
    ctrl.set_search_subfolders(true);
    wait(&mut ctrl);
    assert_eq!(names(&ctrl), ["z.txt", "m.txt", "a.txt"]);
    ctrl.start_advanced_search(SearchRequest {
        name_query: "*.txt".into(),
        contents_query: "one".into(),
        ..Default::default()
    })
    .unwrap();
    ctrl.set_sort(SortColumn::Name, true);
    assert!(wait(&mut ctrl).search_finished);
    assert_eq!(names(&ctrl), ["a.txt", "m.txt"]);
    ctrl.clear_search();
    wait(&mut ctrl);
    assert_eq!((ctrl.state.dir_count, ctrl.state.file_count), (1, 3));
    assert!(ctrl.state.result_rows.is_empty());
}

#[test]
fn controller_finishes_copy_move_delete_and_reports_failures() {
    use gt_files::file_operations::CopyConflictMode;
    fn finish(ctrl: &mut ExplorerController, id: u64, errors: usize) {
        let start = Instant::now();
        loop {
            let (_, outcome) = ctrl.poll_events();
            if outcome.operations_finished.contains(&id) {
                assert!(outcome.reload_directory);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(2));
        }
        let task = ctrl.state.operation_mut(id).unwrap();
        assert!(task.finished_at.is_some() && task.cancel.is_none() && !task.is_running);
        assert_eq!(task.error_count, errors);
        assert_eq!(task.error_samples.len(), errors);
        assert!(task.progress.is_some());
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let source = root.join("data");
    let copied = root.join("copied");
    let moved = root.join("moved");
    fs::write(&source, b"abc").unwrap();
    fs::create_dir(&copied).unwrap();
    fs::create_dir(&moved).unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(root, false);
    wait(&mut ctrl);
    assert!(ctrl.start_delete(vec![]).is_none());
    let id = ctrl
        .start_copy(
            vec![source.clone()],
            copied.clone(),
            CopyConflictMode::Rename,
        )
        .unwrap();
    finish(&mut ctrl, id, 0);
    let id = ctrl
        .start_move(
            vec![copied.join("data")],
            moved.clone(),
            CopyConflictMode::Rename,
        )
        .unwrap();
    finish(&mut ctrl, id, 0);
    assert!(!copied.join("data").exists());
    assert_eq!(fs::read(moved.join("data")).unwrap(), b"abc");
    for errors in [0, 1] {
        let id = ctrl.start_delete(vec![moved.join("data")]).unwrap();
        finish(&mut ctrl, id, errors);
    }
    assert!(!moved.join("data").exists());
    assert_eq!(fs::read(source).unwrap(), b"abc");
}

#[test]
fn delete_many_roots_preserves_unselected_siblings() {
    use gt_files::file_operations::FileOperationService;

    let dir = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for i in 0..64 {
        let parent = dir.path().join(format!("grupo-{i}"));
        let subtree = parent.join("pasta");
        fs::create_dir_all(subtree.join("sub")).unwrap();
        fs::write(subtree.join("sub/arquivo"), b"apagar").unwrap();
        fs::write(parent.join("solto"), b"apagar").unwrap();
        fs::write(parent.join("vizinho"), b"manter").unwrap();
        paths.extend([subtree.join("sub"), subtree, parent.join("solto")]);
    }
    let result = FileOperationService::delete::<fn(_)>(&paths, 8, 8, CancelToken::new(), 1, None);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.processed, 64 * 4);
    for i in 0..64 {
        let parent = dir.path().join(format!("grupo-{i}"));
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
        assert_eq!(fs::read(parent.join("vizinho")).unwrap(), b"manter");
    }
}
