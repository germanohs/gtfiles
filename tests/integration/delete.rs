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
fn delete_removes_read_only_files_in_writable_folders_and_preserves_locked_folders() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let repo_dir = tmp.path().join("repo-git");
    let obj_dir = repo_dir.join(".git/objects/01");
    fs::create_dir_all(&obj_dir).unwrap();
    fs::write(repo_dir.join("normal.txt"), "ok").unwrap();
    let ro_obj = obj_dir.join("371afe620de4f4d31d7630b9b11beeddadca25");
    fs::write(&ro_obj, "objeto git 0444").unwrap();
    set_read_only(&ro_obj, true);

    let del_res = delete(std::slice::from_ref(&repo_dir));
    assert!(del_res.errors.is_empty(), "{:?}", del_res.errors);
    assert!(!ro_obj.exists());
    assert!(!repo_dir.exists());

    // Pasta sem permissão de escrita (0555) continua impedindo a remoção pelo kernel.
    // SAFETY: `geteuid` não recebe ponteiros e apenas consulta o UID efetivo do processo.
    if unsafe { libc::geteuid() } != 0 {
        let locked_dir = tmp.path().join("locked-dir");
        fs::create_dir_all(&locked_dir).unwrap();
        let locked_file = locked_dir.join("protegido.txt");
        fs::write(&locked_file, "intacto").unwrap();
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o555)).unwrap();

        let denied = delete(std::slice::from_ref(&locked_dir));
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(locked_file.exists());
        assert!(locked_dir.exists());
        assert!(!denied.errors.is_empty());
    }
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
