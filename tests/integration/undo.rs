//! O motor deve relatar apenas as raízes que a própria transferência criou.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::{CancelToken, OperationPhase, OperationProgress};
use gt_files::core::paths::normalize_lexical;
use gt_files::core::settings::OperationProfile;

fn service() -> FileOperationService {
    FileOperationService {
        profile: OperationProfile {
            scanners: 4,
            workers: 4,
            refresh_interval_seconds: 1,
        },
        continuous_write: false,
    }
}

fn pairs(mut created: Vec<(PathBuf, PathBuf)>) -> Vec<(PathBuf, PathBuf)> {
    created.sort();
    created
}

fn workspace() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = normalize_lexical(dir.path());
    let dest = root.join("out");
    fs::create_dir(&dest).unwrap();
    (dir, root, dest)
}

fn write(path: &Path, data: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn copy_uses_final_names_for_duplicate_sources_and_ignores_foreign_entries() {
    let (_dir, root, dest) = workspace();
    let a = root.join("a/note.txt");
    let b = root.join("b/note.txt");
    let folder = root.join("album");
    write(&a, "one");
    write(&b, "two");
    write(&folder.join("child/photo"), "photo");
    write(&dest.join("note.txt"), "existing");
    let other = dest.join("note (4).txt");
    let result = service().copy_to(
        &[
            a.clone(),
            b.clone(),
            root.join("unused/../album"),
            folder.join("child"),
        ],
        &dest,
        CancelToken::new(),
        CopyConflictMode::Rename,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing {
                write(&other, "foreign");
            }
        }),
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(
        pairs(result.created),
        pairs(vec![
            (a, dest.join("note (2).txt")),
            (b, dest.join("note (3).txt")),
            (folder, dest.join("album")),
        ])
    );
    assert_eq!(fs::read(dest.join("note (4).txt")).unwrap(), b"foreign");
}

#[cfg(unix)]
#[test]
fn shared_destination_is_checked_again_if_replaced_by_a_link_after_inventory() {
    let (_dir, root, dest) = workspace();
    let files = [root.join("one"), root.join("two")];
    for path in &files {
        write(path, "original");
    }
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let target = dest.clone();
    let outside = other.clone();
    let once = AtomicBool::new(false);
    let result = service().copy_to(
        &files,
        &dest,
        CancelToken::new(),
        CopyConflictMode::Rename,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing && !once.swap(true, Ordering::SeqCst) {
                fs::remove_dir(&target).unwrap();
                std::os::unix::fs::symlink(&outside, &target).unwrap();
            }
        }),
    );
    assert!(!result.errors.is_empty());
    assert!(result.created.is_empty());
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}

#[test]
fn many_selected_files_keep_individual_results_and_late_conflicts() {
    let (_dir, root, dest) = workspace();
    let files: Vec<_> = (0..521).map(|i| root.join(format!("item-{i}"))).collect();
    for (i, path) in files.iter().enumerate() {
        write(path, &i.to_string());
    }
    let late = dest.join("item-260");
    let result = service().copy_to(
        &files,
        &dest,
        CancelToken::new(),
        CopyConflictMode::Rename,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing {
                write(&late, "other");
            }
        }),
    );
    assert_eq!(result.errors.len(), 1);
    assert_eq!(result.final_progress.completed_files, 520);
    assert_eq!(result.final_progress.in_flight_bytes, 0);
    assert_eq!(fs::read(dest.join("item-260")).unwrap(), b"other");
    let expected = files
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i != 260)
        .map(|(i, path)| (path, dest.join(format!("item-{i}"))))
        .collect();
    assert_eq!(pairs(result.created), pairs(expected));
}

#[test]
fn copy_keeps_independent_successes_but_excludes_replacements_partial_trees_and_late_conflicts() {
    let (_dir, root, dest) = workspace();
    let src = root.join("in");
    let names = [
        "good", "folder", "replace", "merge", "late", "late-dir", "partial",
    ];
    for name in [
        "good",
        "replace",
        "late",
        "folder/ok",
        "merge/new",
        "late-dir/file",
        "partial/file",
    ] {
        write(&src.join(name), "new");
    }
    write(&dest.join("replace"), "old");
    write(&dest.join("merge/existing"), "existing");
    let target = dest.clone();
    let failed = src.join("partial/file");
    let once = AtomicBool::new(false);
    let result = service().copy_to(
        &names.map(|name| src.join(name)),
        &dest,
        CancelToken::new(),
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing && !once.swap(true, Ordering::SeqCst) {
                fs::remove_file(&failed).unwrap();
                write(&target.join("late"), "external");
                write(&target.join("late-dir/other"), "external");
            }
        }),
    );
    assert!(!result.errors.is_empty());
    assert_eq!(
        pairs(result.created),
        pairs(vec![
            (src.join("folder"), dest.join("folder")),
            (src.join("good"), dest.join("good")),
        ])
    );
    assert_eq!(fs::read(dest.join("replace")).unwrap(), b"new");
    assert_eq!(fs::read(dest.join("late")).unwrap(), b"external");
    assert_eq!(fs::read(dest.join("merge/new")).unwrap(), b"new");
    assert_eq!(fs::read(dest.join("late-dir/other")).unwrap(), b"external");
}

#[test]
fn move_back_recovers_original_names_and_never_overwrites_a_new_arrival() {
    let (_dir, root, dest) = workspace();
    let src = root.join("in");
    for folder in [&src, &dest] {
        write(&folder.join("archive.tar.gz"), "data");
        write(&folder.join("album/photo"), "photo");
    }
    let paths = [src.join("archive.tar.gz"), src.join("album")];
    let result = service().move_to::<fn(_)>(
        &paths,
        &dest,
        CancelToken::new(),
        CopyConflictMode::Rename,
        None,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(
        pairs(result.created.clone()),
        pairs(vec![
            (paths[0].clone(), dest.join("archive.tar (2).gz")),
            (paths[1].clone(), dest.join("album (2)")),
        ])
    );
    let bad_group = service().move_back::<fn(_)>(&result.created, &root, CancelToken::new(), None);
    assert!(!bad_group.errors.is_empty());
    assert!(bad_group.created.is_empty());
    write(&paths[0], "late");
    let undo = service().move_back::<fn(_)>(&result.created, &src, CancelToken::new(), None);
    assert!(undo.errors.is_empty(), "{:?}", undo.errors);
    assert_eq!(fs::read(&paths[0]).unwrap(), b"late");
    assert_eq!(fs::read(src.join("archive.tar (2).gz")).unwrap(), b"data");
    assert_eq!(fs::read(src.join("album/photo")).unwrap(), b"photo");
    assert!(!dest.join("album (2)").exists());
}

#[test]
fn move_reports_new_roots_only_when_their_individual_deletions_succeeded() {
    let (_dir, root, dest) = workspace();
    let mut paths = Vec::new();
    // Os mesmos nomes já existem no destino. O primeiro de cada grupo é substituído
    // ou mesclado e os demais passam pela cópia com sufixo seguida de exclusão.
    write(&dest.join("file"), "old");
    write(&dest.join("album/old"), "old");
    for parent in ["a", "b", "c"] {
        let parent = root.join(parent);
        write(&parent.join("file"), "file");
        write(&parent.join("album/new"), "new");
        paths.extend([parent.join("file"), parent.join("album")]);
    }
    let fast = root.join("fast");
    write(&fast, "fast");
    paths.push(fast.clone());
    let retained = root.join("c");
    let once = AtomicBool::new(false);
    let result = service().move_to(
        &paths,
        &dest,
        CancelToken::new(),
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Deleting && !once.swap(true, Ordering::SeqCst) {
                write(&retained.join("file"), "changed during copy");
                write(&retained.join("album/late"), "late");
            }
        }),
    );
    assert!(!result.errors.is_empty());
    assert_eq!(
        pairs(result.created),
        pairs(vec![
            (fast, dest.join("fast")),
            (root.join("b/file"), dest.join("file (2)")),
            (root.join("b/album"), dest.join("album (2)")),
        ])
    );
    assert!(root.join("c/file").is_file());
    assert!(root.join("c/album/late").is_file());
    assert!(!root.join("b/album").exists());
    assert!(!root.join("b/file").exists());
}

#[test]
fn cancelled_copy_does_not_offer_an_unfinished_directory_for_undo() {
    let (_dir, root, dest) = workspace();
    let src = root.join("album");
    write(&src.join("photo"), "photo");
    let token = CancelToken::new();
    let stop = token.clone();
    let result = service().copy_to(
        &[src],
        &dest,
        token,
        CopyConflictMode::Rename,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Copying {
                stop.cancel();
            }
        }),
    );
    assert!(result.cancelled);
    assert!(result.created.is_empty());
    assert!(!dest.join("album/photo").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn undo_across_volumes_uses_the_original_name_in_the_copy_plan() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let Ok(other) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    let root = dir.path();
    let dest = other.path();
    if root.metadata().unwrap().dev() == dest.metadata().unwrap().dev() {
        return;
    }
    let source = root.join("file.txt");
    let existing = dest.join("file.txt");
    let moved = dest.join("file (2).txt");
    write(&source, "original");
    write(&existing, "other");
    let result = service().move_to::<fn(_)>(
        std::slice::from_ref(&source),
        dest,
        CancelToken::new(),
        CopyConflictMode::Rename,
        None,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.created, [(source.clone(), moved.clone())]);
    assert!(!source.exists());
    let undone = service().move_back::<fn(_)>(&result.created, root, CancelToken::new(), None);
    assert!(undone.errors.is_empty(), "{:?}", undone.errors);
    assert_eq!(undone.created, [(moved.clone(), source.clone())]);
    assert_eq!(fs::read(source).unwrap(), b"original");
    assert_eq!(fs::read(existing).unwrap(), b"other");
    assert!(!moved.exists());
}
