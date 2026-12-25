use jiff::Timestamp;

use super::*;
use crate::core::settings::OperationProfile;

fn dummy_task(id: u64, kind: OperationKind, is_running: bool) -> OperationTask {
    OperationTask {
        id,
        kind,
        summary: format!("task {id}"),
        profile: OperationProfile {
            scanners: 4,
            workers: 4,
            refresh_interval_seconds: 1,
        },
        cancel: Some(CancelToken::new()),
        finished_at: (!is_running).then(Timestamp::now),
        progress: None,
        simple_percent: None,
        status_text: String::new(),
        is_running,
        cancelled: false,
        error_count: 0,
        error_samples: Vec::new(),
    }
}

#[test]
fn multitask_operation_helpers_manage_concurrent_tasks() {
    let mut st = AppState::new();
    assert!(!st.has_running_operations());

    let id1 = st.alloc_operation_id();
    let id2 = st.alloc_operation_id();
    let id3 = st.alloc_operation_id();
    assert_ne!(id1, id2);
    assert_ne!(id2, id3);

    st.operations
        .push(dummy_task(id1, OperationKind::Copy, true));
    st.operations
        .push(dummy_task(id2, OperationKind::Copy, true));
    st.operations
        .push(dummy_task(id3, OperationKind::ArchiveCompress, false));

    assert_eq!(st.active_operation_count(), 2);
    assert!(st.has_running_operations());

    st.cancel_operation(id1);
    assert!(st.operations[0].is_cancelling());
    assert!(!st.operations[1].is_cancelling());

    st.cancel_all_operations();
    assert!(st.operations[1].is_cancelling());

    // Removing a running task is a no-op; finished tasks can be removed or cleared.
    st.remove_operation(id1);
    assert_eq!(st.operations.len(), 3);
    st.remove_operation(id3);
    assert_eq!(st.operations.len(), 2);

    if let Some(t) = st.operation_mut(id1) {
        t.is_running = false;
    }
    st.clear_finished_operations();
    assert_eq!(st.operations.len(), 1);
    assert_eq!(st.operations[0].id, id2);
}

#[test]
fn tabs_manage_independent_paths_and_history() {
    let mut st = AppState::new();
    assert_eq!(st.tabs.len(), 1);
    assert_eq!(st.active_tab_index, 0);

    st.active_tab_mut().current_path = PathBuf::from("/tmp/a");
    st.active_tab_mut().back_stack.push(PathBuf::from("/tmp"));
    let idx1 = st.open_new_tab(PathBuf::from("/tmp/b"));
    assert_eq!(idx1, 1);
    assert_eq!(st.tabs.len(), 2);
    assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/b"));
    assert!(st.active_tab().back_stack.is_empty());

    assert!(st.switch_tab(0));
    assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/a"));
    assert_eq!(st.active_tab().back_stack, vec![PathBuf::from("/tmp")]);

    assert!(st.cycle_tab(1));
    assert_eq!(st.active_tab_index, 1);
    assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/b"));

    assert!(st.close_tab(1));
    assert_eq!(st.tabs.len(), 1);
    assert_eq!(st.active_tab_index, 0);
    assert_eq!(st.active_tab().current_path, PathBuf::from("/tmp/a"));
    assert!(!st.close_tab(0));
}

#[test]
fn tabs_keep_search_sort_and_history_when_an_earlier_tab_closes() {
    let mut st = AppState::with_settings(Default::default());
    let tab = st.active_tab_mut();
    tab.search_text = "original".to_owned();
    tab.sort_ascending = false;
    tab.active_search_request = Some(SearchRequest::default());
    st.open_new_tab("second".into());
    assert!(st.active_tab().search_text.is_empty());
    assert!(st.active_tab().active_search_request.is_none());
    assert!(!st.active_tab().sort_ascending);
    st.open_new_tab("third".into());
    st.active_tab_mut().forward_stack.push("next".into());
    assert!(st.close_tab(1));
    assert_eq!(st.active_tab_index(), 1);
    assert_eq!(st.active_tab().forward_stack, vec![PathBuf::from("next")]);
    assert!(st.switch_tab(0));
    assert_eq!(st.active_tab().search_text, "original");
    assert!(st.active_tab().active_search_request.is_some());
    assert!(st.active_tab().forward_stack.is_empty());
    assert!(!st.switch_tab(2));
}
