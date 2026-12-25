//! Argumentos de `cp`, `mv` e `rm` como root. Só no Linux: no Windows a elevação reexecuta o
//! próprio programa.
#![cfg(target_os = "linux")]
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

use gt_files::core::file_snapshot::CopyConflictMode;
use gt_files::platform::elevation::{
    build_root_copy_args, build_root_delete_args, build_root_move_args,
};

#[test]
fn copy_arguments_protect_names_and_refuse_invalid_paths() {
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let tricky = tmp.path().join("-rf");

    let copy_replace = build_root_copy_args(
        std::slice::from_ref(&tricky),
        &dest,
        CopyConflictMode::Replace,
    )
    .unwrap();
    assert_eq!(copy_replace[0], "cp");
    assert_eq!(copy_replace[1], "-a");
    assert_eq!(copy_replace[2], "-f");
    assert_eq!(copy_replace[3], "--target-directory");
    assert_eq!(copy_replace[5], "--");
    assert_eq!(copy_replace[6], tricky.as_os_str());

    let copy_rename = build_root_copy_args(
        std::slice::from_ref(&tricky),
        &dest,
        CopyConflictMode::Rename,
    )
    .unwrap();
    assert_eq!(copy_rename[2], "--backup=numbered");

    assert!(build_root_copy_args(&[], &dest, CopyConflictMode::Replace).is_err());
    assert!(build_root_copy_args(&[PathBuf::new()], &dest, CopyConflictMode::Rename).is_err());
    assert!(
        build_root_copy_args(
            std::slice::from_ref(&tricky),
            Path::new(""),
            CopyConflictMode::Rename
        )
        .is_err()
    );
    assert!(
        build_root_copy_args(
            std::slice::from_ref(&dest),
            &dest,
            CopyConflictMode::Replace
        )
        .is_err()
    );
}

#[test]
fn move_arguments_protect_names_and_refuse_invalid_paths() {
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let tricky = tmp.path().join("-rf");
    let moving = |paths: &[PathBuf]| build_root_move_args(paths, &dest, CopyConflictMode::Rename);
    let args = moving(std::slice::from_ref(&tricky)).unwrap();
    assert_eq!(args[0], "mv");
    assert_eq!(args[1], "--backup=numbered");
    assert_eq!(args[2], "--target-directory");
    assert_eq!(args[3], dest);
    assert_eq!(args[4], "--");
    assert_eq!(args[5], tricky);
    assert!(moving(&[]).is_err());
    assert!(moving(&[PathBuf::new()]).is_err());
    assert!(moving(&["/".into()]).is_err());
    assert!(moving(&[tmp.path().into()]).is_err());
    assert!(moving(&[dest.join("existing")]).is_err());
    assert!(moving(&[dest.join("../dest")]).is_err());
}

#[test]
fn delete_arguments_never_accept_the_system_root() {
    let tmp = TempDir::new().unwrap();
    let tricky = tmp.path().join("-rf");
    let del_args = build_root_delete_args(std::slice::from_ref(&tricky)).unwrap();
    assert_eq!(del_args[0], "rm");
    assert_eq!(del_args[1], "-rf");
    assert_eq!(del_args[2], "--");
    assert_eq!(del_args[3], tricky.as_os_str());

    // Safety guard: never allow deleting `/`
    assert!(build_root_delete_args(&[PathBuf::from("/")]).is_err());
    assert!(build_root_delete_args(&[]).is_err());
    assert!(build_root_delete_args(&[tricky, PathBuf::new()]).is_err());
}

/// "Manter ambos" segue o motor normal: o item existente fica e o novo vira "nome (2)".
#[test]
fn root_keep_both_keeps_the_existing_item_and_renames_the_incoming_one() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("src");
    let dest = tmp.path().join("dest");
    fs::create_dir_all(src.join("pasta")).unwrap();
    fs::create_dir_all(dest.join("pasta")).unwrap();
    fs::write(src.join("pasta").join("novo.txt"), "novo").unwrap();
    fs::write(src.join("nota.txt"), "novo").unwrap();
    fs::write(dest.join("nota.txt"), "antigo").unwrap();
    // Executa o comando montado sem o pkexec, como o usuário atual.
    let run = |args: Vec<OsString>| {
        let status = Command::new(&args[0]).args(&args[1..]).status().unwrap();
        assert!(status.success());
    };
    let sources = [src.join("nota.txt"), src.join("pasta")];

    let args = build_root_copy_args(&sources, &dest, CopyConflictMode::Rename).unwrap();
    assert_eq!(args[0], "sh");
    run(args);
    assert_eq!(fs::read_to_string(dest.join("nota.txt")).unwrap(), "antigo");
    assert_eq!(
        fs::read_to_string(dest.join("nota (2).txt")).unwrap(),
        "novo"
    );
    assert!(!dest.join("pasta").join("novo.txt").exists());
    assert!(dest.join("pasta (2)").join("novo.txt").exists());

    run(build_root_move_args(&sources, &dest, CopyConflictMode::Rename).unwrap());
    assert!(!src.join("nota.txt").exists() && !src.join("pasta").exists());
    assert_eq!(
        fs::read_to_string(dest.join("nota (3).txt")).unwrap(),
        "novo"
    );
    assert!(dest.join("pasta (3)").join("novo.txt").exists());
    // Nenhuma cópia de segurança "nome.~1~" do GNU.
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 6);
}
