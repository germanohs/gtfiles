use gt_files::{
    app::controller::{EventOutcome, ExplorerController},
    app::search_service::FileSearchService,
    core::operation_progress::CancelToken,
    core::search_query::{CompiledSearchQuery, ContentSearchMode, SearchRequest},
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
    assert_eq!(ctrl.state.active_tab().current_path, c);
    ctrl.state.active_tab_mut().back_stack = vec![a.clone(), b.clone()];
    fs::remove_dir(b).unwrap();
    ctrl.go_back();
    assert!(wait(&mut ctrl).load_failed.is_some());
    assert!(ctrl.revert_failed_navigation());
    wait(&mut ctrl);
    assert_eq!(ctrl.state.active_tab().current_path, c);
    assert!(ctrl.state.active_tab().forward_stack.is_empty());
    ctrl.go_back();
    wait(&mut ctrl);
    assert_eq!(ctrl.state.active_tab().current_path, a);
    ctrl.go_forward();
    wait(&mut ctrl);
    assert_eq!(ctrl.state.active_tab().current_path, c);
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
        gt_files::app::directory::Watch::start(temp.path()).expect("watch on temporary directory");
    assert!(!w.changed());
    fs::write(temp.path().join("x"), b"x").unwrap();
    assert!(w.changed());
}

#[test]
fn decoder_handles_all_split_points_and_rejects_truncation() {
    use gt_files::app::content_reader::{ResolvedEncoding::*, StrictStreamDecoder};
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
    use gt_files::core::models::SortColumn;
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
        search_subfolders: true,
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
fn advanced_search_uses_form_hidden_and_subfolders_as_given() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "one").unwrap();
    fs::write(root.join(".oculto.txt"), "one").unwrap();
    fs::write(root.join("sub/m.txt"), "one").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.state.settings.search_subfolders = true;
    ctrl.state.show_hidden = true;
    ctrl.navigate(root.clone(), false);
    wait(&mut ctrl);
    let names = |ctrl: &ExplorerController| {
        let mut n: Vec<_> = ctrl
            .state
            .all_items
            .iter()
            .map(|i| i.name.clone())
            .collect();
        n.sort();
        n
    };
    ctrl.start_advanced_search(SearchRequest {
        contents_query: "one".into(),
        ..Default::default()
    })
    .unwrap();
    assert!(wait(&mut ctrl).search_finished);
    assert_eq!(names(&ctrl), ["a.txt"]);
    // Recarregar repete o pedido sem misturar os valores globais.
    ctrl.reload();
    wait(&mut ctrl);
    assert_eq!(names(&ctrl), ["a.txt"]);
    // Os botões da barra valem para a pesquisa ativa.
    ctrl.set_show_hidden(false);
    ctrl.set_show_hidden(true);
    wait(&mut ctrl);
    assert_eq!(names(&ctrl), [".oculto.txt", "a.txt"]);
    ctrl.set_search_subfolders(false);
    ctrl.set_search_subfolders(true);
    wait(&mut ctrl);
    assert_eq!(names(&ctrl), [".oculto.txt", "a.txt", "m.txt"]);
}

#[test]
fn controller_finishes_copy_move_delete_and_reports_failures() {
    use gt_files::app::file_operations::CopyConflictMode;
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
    use gt_files::app::file_operations::FileOperationService;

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

#[test]
fn failed_visit_preserves_both_stacks_at_history_limit() {
    let temp = tempfile::tempdir().unwrap();
    let folder = gt_files::core::paths::normalize_lexical(&temp.path().join("items"));
    let other = gt_files::core::paths::normalize_lexical(&temp.path().join("other"));
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(folder.clone(), false);
    wait(&mut ctrl);
    ctrl.navigate(other.clone(), true);
    wait(&mut ctrl);
    ctrl.go_back();
    wait(&mut ctrl);
    ctrl.state.active_tab_mut().back_stack = vec![folder.clone(); 256];
    ctrl.navigate(temp.path().join("missing"), true);
    assert!(wait(&mut ctrl).load_failed.is_some());
    assert!(ctrl.revert_failed_navigation());
    wait(&mut ctrl);
    assert_eq!(ctrl.state.active_tab().back_stack.len(), 256);
    assert_eq!(
        ctrl.state.active_tab().forward_stack,
        std::slice::from_ref(&other)
    );
    ctrl.go_forward();
    wait(&mut ctrl);
    assert_eq!(ctrl.state.active_tab().current_path, other);
    assert_eq!(ctrl.state.active_tab().back_stack.len(), 193);
}

#[test]
fn export_keeps_its_original_order_across_sort_and_navigation() {
    use gt_files::core::models::SortColumn;
    let temp = tempfile::tempdir().unwrap();
    let folder = gt_files::core::paths::normalize_lexical(&temp.path().join("items"));
    let other = gt_files::core::paths::normalize_lexical(&temp.path().join("other"));
    let out = temp.path().join("export.txt");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(folder.join("b"), "b").unwrap();
    fs::write(folder.join("a"), "a").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(folder.clone(), false);
    wait(&mut ctrl);
    ctrl.set_sort(SortColumn::Name, false);
    ctrl.export_search_results_async(out.clone(), false);
    ctrl.set_sort(SortColumn::Name, true);
    ctrl.navigate(other.clone(), true);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exported = false;
    while !exported || ctrl.state.is_loading {
        let (_, events) = ctrl.poll_events();
        if let Some((message, error)) = events.toast_notice {
            assert!(!error, "{message}");
            exported = true;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ctrl.state.active_tab().current_path, other);
    let expected = format!(
        "{}\n{}\n",
        folder.join("b").display(),
        folder.join("a").display()
    );
    assert_eq!(fs::read_to_string(out).unwrap(), expected);
}

#[test]
fn controller_emits_only_undoable_transfers_and_does_not_undo_the_undo() {
    use gt_files::app::file_operations::CopyConflictMode;
    use gt_files::app::state::TransferChange;

    fn finish(ctrl: &mut ExplorerController, id: u64) -> Vec<TransferChange> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let (_, out) = ctrl.poll_events();
            if out.operations_finished.contains(&id) {
                assert_eq!(ctrl.state.operation_mut(id).unwrap().error_count, 0);
                return out.transfers;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let original = root.join("src");
    let target = root.join("dest");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&target).unwrap();
    let path = original.join("example.txt");
    fs::write(&path, b"1").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(root, false);
    wait(&mut ctrl);
    let id = ctrl
        .start_copy(vec![path.clone()], target.clone(), CopyConflictMode::Rename)
        .unwrap();
    let changes = finish(&mut ctrl, id);
    let [TransferChange::Copied(copies)] = changes.as_slice() else {
        panic!("{changes:?}");
    };
    assert_eq!(copies, &[target.join("example.txt")]);

    fs::write(&path, b"2").unwrap();
    let id = ctrl
        .start_move(vec![path.clone()], target.clone(), CopyConflictMode::Rename)
        .unwrap();
    let mut changes = finish(&mut ctrl, id);
    let Some(TransferChange::Moved(mut groups)) = changes.pop() else {
        panic!()
    };
    assert_eq!(groups.len(), 1);
    let items = groups.remove(&original).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].0, path);
    assert_ne!(items[0].1, copies[0]);
    let id = ctrl.start_move_back(items, original).unwrap();
    assert!(finish(&mut ctrl, id).is_empty());
    assert_eq!(fs::read(path).unwrap(), b"2");
    assert_eq!(fs::read(&copies[0]).unwrap(), b"1");

    let id = ctrl.start_delete(copies.clone()).unwrap();
    assert!(finish(&mut ctrl, id).is_empty());
}

#[test]
fn transfer_checks_run_before_writing_and_conflicts_survive_a_tab_change() {
    use gt_files::app::controller::EventOutcome;
    use gt_files::app::file_operations::CopyConflictMode;
    use gt_files::app::state::{Transfer, TransferChange};

    fn drain(ctrl: &mut ExplorerController) -> EventOutcome {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let (_, out) = ctrl.poll_events();
            if !ctrl.state.has_running_operations() {
                return out;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("note.txt");
    let dest = root.join("dest");
    let other = root.join("other");
    fs::create_dir(&dest).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(&source, b"original").unwrap();
    fs::write(dest.join("note.txt"), b"already here").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(root.clone(), false);
    wait(&mut ctrl);
    let id = ctrl
        .request_transfer(
            vec![source.clone()],
            dest.clone(),
            Transfer::Move,
            None,
            false,
        )
        .unwrap();
    ctrl.navigate(other.clone(), true);
    let mut out = drain(&mut ctrl);
    assert!(out.transfers.is_empty() && out.operations_finished.is_empty());
    assert!(ctrl.state.operation_mut(id).is_none());
    let request = out.conflicts.pop().unwrap();
    assert_eq!(request.target, dest);
    assert_eq!(request.kind, Transfer::Move);
    assert_eq!(request.conflicts, ["note.txt"]);
    assert_eq!(fs::read(&source).unwrap(), b"original");
    assert_eq!(fs::read(dest.join("note.txt")).unwrap(), b"already here");
    ctrl.request_transfer(
        request.paths,
        request.target,
        request.kind,
        Some(CopyConflictMode::Rename),
        false,
    )
    .unwrap();
    let out = drain(&mut ctrl);
    assert!(matches!(
        out.transfers.as_slice(),
        [TransferChange::Moved(_)]
    ));
    assert_eq!(fs::read(dest.join("note (2).txt")).unwrap(), b"original");
    assert!(!source.exists() && !other.join("note.txt").exists());

    let missing = root.join("missing");
    let id = ctrl
        .request_transfer(
            vec![dest.join("note.txt")],
            missing.clone(),
            Transfer::Copy,
            None,
            false,
        )
        .unwrap();
    let out = drain(&mut ctrl);
    assert!(out.toast_notice.is_some_and(|(_, error)| error));
    assert!(!missing.exists() && ctrl.state.operation_mut(id).is_none());

    ctrl.request_transfer(
        vec![dest.join("note.txt")],
        other.clone(),
        Transfer::Copy,
        None,
        false,
    )
    .unwrap();
    let out = drain(&mut ctrl);
    assert!(matches!(
        out.transfers.as_slice(),
        [TransferChange::Copied(_)]
    ));
    assert!(out.conflicts.is_empty());
    assert_eq!(fs::read(other.join("note.txt")).unwrap(), b"already here");
}
