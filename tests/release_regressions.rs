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
    let mut w = gt_files::app::dir_cache::Watch::start(temp.path()).expect("watch on temporary directory");
    assert!(!w.changed());
    fs::write(temp.path().join("x"), b"x").unwrap();
    assert!(w.changed());
}
