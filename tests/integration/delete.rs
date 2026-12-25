//! Exclusão: só o que foi pedido e só o que ainda é o mesmo arquivo.
use std::fs;
use tempfile::TempDir;

use crate::common::{delete, sample_tree, set_read_only};

#[test]
fn whole_tree_is_removed_and_the_neighbor_stays() {
    let tmp = TempDir::new().unwrap();
    let selected = tmp.path().join("selected");
    let neighbor = tmp.path().join("neighbor");
    sample_tree(&selected);
    sample_tree(&neighbor);
    let result = delete(std::slice::from_ref(&selected));
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert!(!selected.exists());
    assert!(neighbor.join("pasta-0/subpasta/arquivo-0.txt").exists());
}

#[test]
fn read_only_file_and_its_folder_stay() {
    let tmp = TempDir::new().unwrap();
    let del_dir = tmp.path().join("del-guard");
    fs::create_dir_all(&del_dir).unwrap();
    fs::write(del_dir.join("normal.txt"), "ok").unwrap();
    let ro_del = del_dir.join("readonly.txt");
    fs::write(&ro_del, "protegido").unwrap();
    set_read_only(&ro_del, true);

    let del_res = delete(std::slice::from_ref(&del_dir));
    assert!(!del_dir.join("normal.txt").exists());
    assert!(ro_del.exists()); // Read-only preserved!
    assert!(del_dir.exists()); // Non-empty dir not force-deleted!
    assert!(del_res.errors.len() >= 2);
    assert!(del_res.final_progress.percent() < 100.0);
    set_read_only(&ro_del, false);
}

#[test]
fn delete_many_roots_preserves_unselected_siblings() {
    let dir = TempDir::new().unwrap();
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
    let result = delete(&paths);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.processed, 64 * 4);
    for i in 0..64 {
        let parent = dir.path().join(format!("grupo-{i}"));
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 1);
        assert_eq!(fs::read(parent.join("vizinho")).unwrap(), b"manter");
    }
}
