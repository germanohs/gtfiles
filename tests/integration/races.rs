//! O que muda no disco, ou é cancelado, no meio de uma operação.
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::TempDir;

use crate::common::symlink;
use gt_files::app::file_operations::{
    CopyConflictMode, FileOperationService, PlannedFile, capture_destination_file,
    copy_planned_file,
};
use gt_files::core::file_snapshot::FileSnapshot;
use gt_files::core::operation_progress::{CancelToken, OperationPhase, OperationProgress};
use gt_files::platform::copier::NativeCopier;

/// Grava em `to` outro arquivo com o tamanho e a data de `from`.
fn same_size_and_date(from: &Path, to: &Path) {
    let mtime = fs::metadata(from).unwrap().modified().unwrap();
    fs::write(to, "xxxx").unwrap();
    File::options()
        .write(true)
        .open(to)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
}

#[test]
fn destination_changed_during_the_copy_is_kept() {
    let tmp = TempDir::new().unwrap();
    let src_file = tmp.path().join("shared.txt");
    fs::write(&src_file, "novo conteúdo").unwrap();
    let toctou_dst = tmp.path().join("toctou");
    fs::create_dir_all(&toctou_dst).unwrap();
    let toctou_target = toctou_dst.join("shared.txt");
    fs::write(&toctou_target, "snapshot inicial").unwrap();
    let planned = PlannedFile {
        source: src_file.clone(),
        target: Some(toctou_target.clone()),
        snapshot: FileSnapshot::from_metadata(&fs::symlink_metadata(&src_file).unwrap()),
        conflict_mode: CopyConflictMode::Replace,
        existing_target: capture_destination_file(&toctou_target).unwrap(),
    };
    let mut copier = NativeCopier::new();
    let mut mutated = false;
    let err = copy_planned_file(&planned, &mut copier, &CancelToken::new(), &mut |_| {
        if !mutated {
            mutated = true;
            fs::write(&toctou_target, "modificado concorrentemente!").unwrap();
        }
        Ok(())
    });
    assert!(err.is_err());
    assert_eq!(
        fs::read_to_string(&toctou_target).unwrap(),
        "modificado concorrentemente!"
    );
    // Verify no leftover .gt-*.tmp files
    for e in fs::read_dir(&toctou_dst).unwrap().flatten() {
        assert!(!e.file_name().to_string_lossy().ends_with(".tmp"));
    }
}

#[test]
fn replace_rechecks_the_parent_and_leaves_no_temp_in_a_moved_folder() {
    for link_to_outside in [false, true] {
        let tmp = TempDir::new().unwrap();
        let source = tmp.path().join("src");
        let dest = tmp.path().join("dest");
        let moved = tmp.path().join("moved");
        let outside = tmp.path().join("outside");
        fs::create_dir(&dest).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(&source, b"new data").unwrap();
        fs::write(dest.join("file"), b"original").unwrap();
        fs::write(outside.join("file"), b"outside").unwrap();
        let plan = PlannedFile {
            source: source.clone(),
            target: Some(dest.join("file")),
            snapshot: FileSnapshot::from_metadata(&fs::metadata(&source).unwrap()),
            conflict_mode: CopyConflictMode::Replace,
            existing_target: capture_destination_file(&dest.join("file")).unwrap(),
        };
        let mut swapped = false;
        let result = copy_planned_file(
            &plan,
            &mut NativeCopier::new(),
            &CancelToken::new(),
            &mut |_| {
                if !swapped {
                    swapped = true;
                    fs::rename(&dest, &moved).unwrap();
                    if link_to_outside {
                        symlink(&outside, &dest).unwrap();
                    } else {
                        // O mesmo inode em outra pasta passaria pela verificação só do arquivo.
                        fs::create_dir(&dest).unwrap();
                        fs::hard_link(moved.join("file"), dest.join("file")).unwrap();
                    }
                }
                Ok(())
            },
        );
        assert!(swapped && result.is_err());
        assert_eq!(fs::read(&source).unwrap(), b"new data");
        assert_eq!(fs::read(moved.join("file")).unwrap(), b"original");
        assert_eq!(fs::read(outside.join("file")).unwrap(), b"outside");
        if !link_to_outside {
            assert_eq!(fs::read(dest.join("file")).unwrap(), b"original");
        }
        for folder in [&outside, &moved, &dest] {
            assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
        }
    }
}

#[test]
fn cancelling_continuous_write_before_publication_preserves_both_paths() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("origem");
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    let target = dest.join("arquivo");
    fs::write(&source, b"conteudo").unwrap();
    File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_len((32 << 20) + 17)
        .unwrap();
    let snapshot = FileSnapshot::from_metadata(&fs::metadata(&source).unwrap());
    let mut copier = NativeCopier::new();
    copier.continuous_write = true;
    for replace in [false, true] {
        if replace {
            fs::write(&target, b"anterior").unwrap();
        }
        let plan = PlannedFile {
            source: source.clone(),
            target: Some(target.clone()),
            snapshot,
            conflict_mode: CopyConflictMode::Replace,
            existing_target: capture_destination_file(&target).unwrap(),
        };
        let token = CancelToken::new();
        let mut written = 0;
        let err = copy_planned_file(&plan, &mut copier, &token, &mut |n| {
            written += n;
            if written == snapshot.len {
                token.cancel();
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(written, snapshot.len);
        assert_eq!(fs::metadata(&source).unwrap().len(), snapshot.len);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), usize::from(replace));
        if replace {
            assert_eq!(fs::read(&target).unwrap(), b"anterior");
        }
    }
}

/// Cópia sem arquivo a substituir: nada aparece na pasta antes de ficar pronto, um arquivo que
/// surgiu no meio é preservado e um link no caminho de destino não é atravessado.
#[test]
fn copy_new_file_appears_only_complete_and_never_overwrites() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem.bin");
    fs::write(&src, vec![7u8; 300_000]).unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o640)).unwrap();
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&dst).unwrap();
    let plan = |target: PathBuf| PlannedFile {
        source: src.clone(),
        target: Some(target),
        snapshot: FileSnapshot::from_metadata(&fs::symlink_metadata(&src).unwrap()),
        conflict_mode: CopyConflictMode::Rename,
        existing_target: None,
    };
    let mut copier = NativeCopier::new();

    let target = dst.join("copia.bin");
    let mut seen_during_copy = usize::MAX;
    copy_planned_file(
        &plan(target.clone()),
        &mut copier,
        &CancelToken::new(),
        &mut |_| {
            // Durante a cópia o arquivo ainda não tem nome.
            seen_during_copy = fs::read_dir(&dst)
                .unwrap()
                .filter(|e| File::open(e.as_ref().unwrap().path()).is_ok())
                .count();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen_during_copy, 0, "nada visível na pasta durante a cópia");
    assert_eq!(fs::read(&target).unwrap(), fs::read(&src).unwrap());
    let (m_src, m_dst) = (fs::metadata(&src).unwrap(), fs::metadata(&target).unwrap());
    assert_eq!(m_dst.permissions().mode() & 0o777, 0o640);
    assert_eq!(m_dst.modified().unwrap(), m_src.modified().unwrap());

    let late = dst.join("tardio.bin");
    // Um arquivo que surge no meio da cópia deve ser preservado.
    let err = copy_planned_file(
        &plan(late.clone()),
        &mut copier,
        &CancelToken::new(),
        &mut |_| {
            fs::write(&late, "intruso").unwrap();
            Ok(())
        },
    );
    assert!(err.is_err());
    assert_eq!(fs::read_to_string(&late).unwrap(), "intruso");
    assert_eq!(
        fs::read_dir(&dst).unwrap().count(),
        2,
        "sem sobra de temporário"
    );

    let outside = tmp.path().join("fora");
    fs::create_dir_all(&outside).unwrap();
    let link = tmp.path().join("atalho");
    symlink(&outside, &link).unwrap();
    assert!(
        copy_planned_file(
            &plan(link.join("x.bin")),
            &mut copier,
            &CancelToken::new(),
            &mut |_| Ok(())
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

/// Entre a varredura e a exclusão: um arquivo trocado por outro de mesmo tamanho e mesma data
/// fica, e uma pasta trocada por link não leva a apagar nada do outro lado.
#[test]
fn delete_keeps_swapped_file_and_does_not_follow_swapped_folder() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("apagar");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "aaaa").unwrap();
    fs::write(root.join("b.txt"), "bbbb").unwrap();
    fs::write(root.join("sub/c.txt"), "cccc").unwrap();
    let outside = tmp.path().join("fora");
    fs::create_dir_all(&outside).unwrap();

    let (root2, outside2) = (root.clone(), outside.clone());
    let swapped = AtomicBool::new(false);
    let res = FileOperationService::delete(
        std::slice::from_ref(&root),
        1,
        1,
        CancelToken::new(),
        1,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Deleting && !swapped.swap(true, Ordering::SeqCst) {
                let a = root2.join("a.txt");
                fs::rename(&a, root2.join("a.old")).unwrap();
                same_size_and_date(&root2.join("a.old"), &a);
                same_size_and_date(&root2.join("sub/c.txt"), &outside2.join("c.txt"));
                fs::rename(root2.join("sub"), root2.join("sub.real")).unwrap();
                symlink(&outside2, root2.join("sub")).unwrap();
            }
        }),
    );
    assert!(!root.join("b.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "xxxx",
        "o arquivo novo ficou"
    );
    assert_eq!(
        fs::read_to_string(outside.join("c.txt")).unwrap(),
        "xxxx",
        "nada do outro lado do link"
    );
    assert!(root.join("sub.real/c.txt").exists());
    assert!(res.errors.len() >= 2, "{:?}", res.errors);
}

/// Entre a varredura e a substituição: um destino trocado por outro arquivo de mesmo tamanho e
/// mesma data é preservado.
#[test]
fn replace_keeps_swapped_destination_file() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem/pacote");
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(dst.join("pacote")).unwrap();
    fs::write(src.join("a.txt"), "novo").unwrap();
    let target = dst.join("pacote/a.txt");
    fs::write(&target, "aaaa").unwrap();

    let target2 = target.clone();
    let swapped = AtomicBool::new(false);
    let res = FileOperationService::copy(
        std::slice::from_ref(&src),
        &dst,
        1,
        1,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Copying && !swapped.swap(true, Ordering::SeqCst) {
                let old = target2.with_extension("old");
                fs::rename(&target2, &old).unwrap();
                same_size_and_date(&old, &target2);
            }
        }),
    );
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "xxxx",
        "o arquivo novo ficou"
    );
    assert_eq!(res.errors.len(), 1, "{:?}", res.errors);
}

#[test]
fn cancellation_after_inventory_never_starts_copy_or_delete() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("data");
    let dest = tmp.path().join("dst");
    fs::create_dir_all(folder.join("a/b")).unwrap();
    fs::write(folder.join("a/b/input"), b"preserve").unwrap();

    for deleting in [false, true] {
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let progress = Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing {
                assert_eq!((p.total_files, p.total_directories), (1, 3));
                stop.cancel();
            }
        });
        let paths = std::slice::from_ref(&folder);
        let result = if deleting {
            FileOperationService::delete(paths, 8, 8, cancel, 1, progress)
        } else {
            FileOperationService::copy(
                paths,
                &dest,
                8,
                8,
                cancel,
                1,
                CopyConflictMode::Rename,
                progress,
            )
        };
        assert!(result.cancelled);
        assert_eq!(result.final_progress.phase, OperationPhase::Cancelled);
        assert_eq!(result.processed, 0);
        assert!(!dest.exists());
        assert_eq!(fs::read(folder.join("a/b/input")).unwrap(), b"preserve");
    }
}

#[test]
fn invalid_destination_after_inventory_stops_before_copy() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("origem");
    let dest = tmp.path().join("destino");
    fs::write(&source, "dados").unwrap();
    fs::create_dir(&dest).unwrap();

    let replaced = dest.clone();
    let changed = AtomicBool::new(false);
    let result = FileOperationService::copy(
        std::slice::from_ref(&source),
        &dest,
        4,
        4,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(move |progress: OperationProgress| {
            if progress.phase == OperationPhase::Preparing && !changed.swap(true, Ordering::SeqCst)
            {
                fs::remove_dir(&replaced).unwrap();
                fs::write(&replaced, "preservar").unwrap();
            }
            assert_ne!(progress.phase, OperationPhase::Copying);
        }),
    );
    assert_eq!(result.final_progress.errors, 1);
    assert_eq!(result.processed, 0);
    assert_eq!(fs::read_to_string(source).unwrap(), "dados");
    assert_eq!(fs::read_to_string(dest).unwrap(), "preservar");
}

#[test]
fn copy_rejects_a_different_source_with_matching_length_and_time() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("origem");
    let old = tmp.path().join("anterior");
    let target = tmp.path().join("copia");
    fs::write(&source, b"abcd").unwrap();
    let plan = PlannedFile {
        source: source.clone(),
        target: Some(target.clone()),
        snapshot: FileSnapshot::from_metadata(&fs::metadata(&source).unwrap()),
        conflict_mode: CopyConflictMode::Rename,
        existing_target: None,
    };
    fs::rename(&source, &old).unwrap();
    same_size_and_date(&old, &source);
    let result = copy_planned_file(
        &plan,
        &mut NativeCopier::new(),
        &CancelToken::new(),
        &mut |_| Ok(()),
    );
    assert!(result.is_err());
    assert!(!target.exists());
    assert_eq!(fs::read(&old).unwrap(), b"abcd");
    assert_eq!(fs::read(&source).unwrap(), b"xxxx");
}

#[test]
fn new_copy_is_never_published_to_a_folder_moved_during_the_transfer() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("src");
    let dest = tmp.path().join("dest");
    let moved = tmp.path().join("moved");
    fs::create_dir(&dest).unwrap();
    fs::write(&source, b"new data").unwrap();
    let plan = PlannedFile {
        source: source.clone(),
        target: Some(dest.join("file")),
        snapshot: FileSnapshot::from_metadata(&fs::metadata(&source).unwrap()),
        conflict_mode: CopyConflictMode::Rename,
        existing_target: None,
    };
    let mut swapped = false;
    let result = copy_planned_file(
        &plan,
        &mut NativeCopier::new(),
        &CancelToken::new(),
        &mut |_| {
            if !swapped {
                swapped = true;
                fs::rename(&dest, &moved).unwrap();
                fs::create_dir(&dest).unwrap();
            }
            Ok(())
        },
    );
    assert!(swapped && result.is_err());
    assert_eq!(fs::read(&source).unwrap(), b"new data");
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&moved).unwrap().count(), 0);
}
