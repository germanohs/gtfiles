use gt_files::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::operation_progress::CancelToken;
use std::fs;
use tempfile::TempDir;

fn mv(paths: &[std::path::PathBuf], dest: &std::path::Path, mode: CopyConflictMode) -> gt_files::operation_progress::OperationResult {
    FileOperationService::move_items(paths, dest, 4, 4, CancelToken::new(), 1, mode, None::<fn(_)>)
}

#[test]
fn move_same_filesystem_is_rename_and_keeps_content() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), b"conteudo").unwrap();
    fs::write(tmp.path().join("solto.txt"), b"x").unwrap();
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();

    let res = mv(&[src.clone(), tmp.path().join("solto.txt")], &dest, CopyConflictMode::Rename);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(!src.exists());
    assert!(!tmp.path().join("solto.txt").exists());
    assert_eq!(fs::read(dest.join("origem/sub/a.txt")).unwrap(), b"conteudo");
    assert!(dest.join("solto.txt").exists());
}

#[test]
fn move_conflict_rename_keeps_both() {
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("nota.txt"), b"antigo").unwrap();
    fs::write(tmp.path().join("nota.txt"), b"novo").unwrap();
    let res = mv(&[tmp.path().join("nota.txt")], &dest, CopyConflictMode::Rename);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert_eq!(fs::read(dest.join("nota.txt")).unwrap(), b"antigo");
    let names: Vec<_> = fs::read_dir(&dest).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names.len(), 2);
}

#[test]
fn move_replace_merges_folders_then_removes_source() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("pasta");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a.txt"), b"novo").unwrap();
    fs::write(src.join("b.txt"), b"b").unwrap();
    let dest = tmp.path().join("destino");
    fs::create_dir_all(dest.join("pasta")).unwrap();
    fs::write(dest.join("pasta/a.txt"), b"velho").unwrap();
    fs::write(dest.join("pasta/c.txt"), b"fica").unwrap();
    let res = mv(&[src.clone()], &dest, CopyConflictMode::Replace);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(!src.exists());
    assert_eq!(fs::read(dest.join("pasta/a.txt")).unwrap(), b"novo");
    assert_eq!(fs::read(dest.join("pasta/c.txt")).unwrap(), b"fica");
    assert!(dest.join("pasta/b.txt").exists());
}

#[test]
fn move_into_itself_or_same_folder_is_refused() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("pasta");
    fs::create_dir_all(src.join("dentro")).unwrap();
    let res = mv(&[src.clone()], &src.join("dentro"), CopyConflictMode::Rename);
    assert!(!res.errors.is_empty());
    assert!(src.exists());
    let res = mv(&[src.clone()], tmp.path(), CopyConflictMode::Rename);
    assert!(!res.errors.is_empty());
    assert!(src.exists());
}
