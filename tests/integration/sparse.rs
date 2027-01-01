//! Arquivos com buracos entre dois sistemas de arquivos, comparados por conteúdo.
use std::fs::{self, File};
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::Path;

use crate::common::{copy, mv, tree, two_volumes};
use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::CancelToken;

const MIB: u64 = 1 << 20;

/// Só os trechos `(início, fim)` têm dados. O resto é buraco.
fn write_ranges(path: &Path, len: u64, ranges: &[(u64, u64)]) {
    let file = File::create(path).unwrap();
    file.set_len(len).unwrap();
    for &(start, end) in ranges {
        let data: Vec<_> = (start..end).map(|i| (i % 251) as u8 + 1).collect();
        file.write_all_at(&data, start).unwrap();
    }
}

/// O começo de um disco qcow2 real: trechos curtos com buracos entre eles.
fn write_disk_image(path: &Path) {
    let ranges = [
        (0, 200_704),
        (262_144, 348_160),
        (393_216, 458_752),
        (503_808, MIB),
    ];
    write_ranges(path, 2 * MIB + 19, &ranges);
}

fn sample(root: &Path) {
    fs::create_dir(root).unwrap();
    write_disk_image(&root.join("disco.qcow2"));
    // Um executável costuma ter o buraco pouco antes do fim.
    let elf = [(0, 3 * MIB - 8192), (3 * MIB, 3 * MIB + 5000)];
    write_ranges(&root.join("executável"), 3 * MIB + 5000, &elf);
    write_ranges(&root.join("buraco no fim"), MIB, &[(0, 700_416)]);
    write_ranges(&root.join("só buraco"), MIB, &[]);
    write_ranges(&root.join("vazio"), 0, &[]);
    write_ranges(&root.join("comum"), 40 * MIB, &[(0, 40 * MIB)]);
    // O bastante para a fila própria dos arquivos pequenos, metade deles com buracos.
    fs::create_dir(root.join("pequenos")).unwrap();
    for i in 0..160 {
        let path = root.join(format!("pequenos/{i}"));
        if i % 2 == 0 {
            write_ranges(
                &path,
                96 << 10,
                &[(0, 4096), (8192, 12_288), (20_480, 24_576)],
            );
        } else {
            write_ranges(&path, 100 + i, &[(0, 100 + i)]);
        }
    }
}

#[test]
fn copy_between_volumes_is_identical_and_keeps_the_holes() {
    let Some((first, second)) = two_volumes() else {
        return;
    };
    let source = first.path().join("dados");
    sample(&source);
    for (workers, mode) in [
        (1, CopyConflictMode::Rename),
        (8, CopyConflictMode::Rename),
        // A primeira cópia já está lá: cada arquivo é substituído.
        (8, CopyConflictMode::Replace),
    ] {
        let result = FileOperationService::copy::<fn(_)>(
            std::slice::from_ref(&source),
            second.path(),
            workers,
            workers,
            CancelToken::new(),
            1,
            mode,
            None,
        );
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        let copy = match result.created.as_slice() {
            [(_, copy)] => copy.clone(),
            _ => second.path().join("dados"),
        };
        assert_eq!(tree(&source), tree(&copy));
        let disk = |path: &Path| fs::metadata(path).unwrap().blocks() * 512;
        if disk(&source.join("só buraco")) < MIB {
            assert!(disk(&copy.join("só buraco")) < MIB);
            assert!(disk(&copy.join("disco.qcow2")) < 2 * MIB);
        }
    }
}

/// Só o disco, sem outro arquivo que acuse erro. Mover apaga a origem no fim, então uma cópia
/// trocada que termina bem aqui é perda de dados.
#[test]
fn a_disk_image_survives_a_copy_and_a_move_between_volumes() {
    let Some((first, second)) = two_volumes() else {
        return;
    };
    let source = first.path().join("disco.qcow2");
    write_disk_image(&source);
    let original = fs::read(&source).unwrap();
    for (transfer, name) in [
        (copy as fn(&[_], &Path, _) -> _, "disco.qcow2"),
        (mv, "disco (2).qcow2"),
    ] {
        let result = transfer(
            std::slice::from_ref(&source),
            second.path(),
            CopyConflictMode::Rename,
        );
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert!(
            fs::read(second.path().join(name)).unwrap() == original,
            "{name} difere da origem, que {}",
            if source.exists() {
                "ficou"
            } else {
                "foi apagada"
            }
        );
    }
    assert!(!source.exists());
}

#[test]
fn move_between_volumes_delivers_the_same_tree_before_removing_the_source() {
    let Some((first, second)) = two_volumes() else {
        return;
    };
    let source = first.path().join("dados");
    sample(&source);
    let original = tree(&source);
    let result = mv(
        std::slice::from_ref(&source),
        second.path(),
        CopyConflictMode::Rename,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(tree(&second.path().join("dados")), original);
    assert!(!source.exists());
}

#[test]
fn move_between_volumes_keeps_every_source_if_one_item_fails() {
    // SAFETY: `geteuid` não recebe ponteiros e apenas consulta o UID efetivo do processo.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let Some((first, second)) = two_volumes() else {
        return;
    };
    let source = first.path().join("dados");
    sample(&source);
    let original = tree(&source);
    let locked = source.join("disco.qcow2");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let result = mv(
        std::slice::from_ref(&source),
        second.path(),
        CopyConflictMode::Rename,
    );
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!result.errors.is_empty());
    assert_eq!(tree(&source), original);
}
