//! Transferências pedidas ao controlador: conclusão, falhas, conflitos e desfazer.
use std::fs;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

use crate::common::wait;
use gt_files::app::controller::{EventOutcome, ExplorerController};
use gt_files::app::file_operations::CopyConflictMode;
use gt_files::app::state::{Transfer, TransferChange};

#[test]
fn controller_finishes_copy_move_delete_and_reports_failures() {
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
    let tmp = TempDir::new().unwrap();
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
        .request_transfer(
            vec![source.clone()],
            copied.clone(),
            Transfer::Copy,
            Some(CopyConflictMode::Rename),
            false,
        )
        .unwrap();
    finish(&mut ctrl, id, 0);
    let id = ctrl
        .request_transfer(
            vec![copied.join("data")],
            moved.clone(),
            Transfer::Move,
            Some(CopyConflictMode::Rename),
            false,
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
fn controller_emits_only_undoable_transfers_and_does_not_undo_the_undo() {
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

    let temp = TempDir::new().unwrap();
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
        .request_transfer(
            vec![path.clone()],
            target.clone(),
            Transfer::Copy,
            Some(CopyConflictMode::Rename),
            false,
        )
        .unwrap();
    let changes = finish(&mut ctrl, id);
    let [
        TransferChange::Copied {
            paths: copies,
            completed,
        },
    ] = changes.as_slice()
    else {
        panic!("{changes:?}");
    };
    assert_eq!(copies, &[target.join("example.txt")]);
    assert!(*completed <= jiff::Timestamp::now());

    fs::write(&path, b"2").unwrap();
    let id = ctrl
        .request_transfer(
            vec![path.clone()],
            target.clone(),
            Transfer::Move,
            Some(CopyConflictMode::Rename),
            false,
        )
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

    let temp = TempDir::new().unwrap();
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
        [TransferChange::Copied { .. }]
    ));
    assert!(out.conflicts.is_empty());
    assert_eq!(fs::read(other.join("note.txt")).unwrap(), b"already here");
}
