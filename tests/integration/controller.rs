//! Controlador da interface: navegação, filtro, pesquisa e exportação.
use std::fs;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

use crate::common::wait;
use gt_files::app::controller::ExplorerController;
use gt_files::core::models::SortColumn;
use gt_files::core::paths::normalize_lexical;
use gt_files::core::search_query::SearchRequest;

#[test]
fn relative_path_and_failed_history_do_not_skip_an_extra_folder() {
    let temp = TempDir::new().unwrap();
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
fn failed_visit_preserves_both_stacks_at_history_limit() {
    let temp = TempDir::new().unwrap();
    let folder = normalize_lexical(&temp.path().join("items"));
    let other = normalize_lexical(&temp.path().join("other"));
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
fn controller_keeps_filter_and_order_on_reload_and_recursive_search() {
    let tmp = TempDir::new().unwrap();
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
    let tmp = TempDir::new().unwrap();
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
fn export_keeps_its_original_order_across_sort_and_navigation() {
    let temp = TempDir::new().unwrap();
    let folder = normalize_lexical(&temp.path().join("items"));
    let other = normalize_lexical(&temp.path().join("other"));
    let out = temp.path().join("export.txt");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(folder.join("b"), "b").unwrap();
    fs::write(folder.join("a"), "a").unwrap();
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(folder.clone(), false);
    wait(&mut ctrl);
    ctrl.start_advanced_search(SearchRequest {
        name_query: "*".into(),
        ..Default::default()
    })
    .unwrap();
    assert!(wait(&mut ctrl).search_finished);
    // De A a Z e, na segunda vez, de Z a A.
    ctrl.sort_results(SortColumn::Name);
    ctrl.sort_results(SortColumn::Name);
    let files = ctrl.state.result_rows.files().collect();
    let items = ctrl.state.all_items.clone();
    ctrl.export_search_results_async(out.clone(), items, files, false);
    ctrl.sort_results(SortColumn::Name);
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
