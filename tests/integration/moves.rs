//! Mover: renomear no mesmo disco, mesclar pastas e conflitos de nome.
use std::fs;
use std::path::Path;
use tempfile::TempDir;

use crate::common::mv;
use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::{CancelToken, OperationPhase, OperationProgress};

#[test]
fn move_same_filesystem_is_rename_and_keeps_content() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), b"conteudo").unwrap();
    fs::write(tmp.path().join("solto.txt"), b"x").unwrap();
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();

    let res = mv(
        &[src.clone(), tmp.path().join("solto.txt")],
        &dest,
        CopyConflictMode::Rename,
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(!src.exists());
    assert!(!tmp.path().join("solto.txt").exists());
    assert_eq!(
        fs::read(dest.join("origem/sub/a.txt")).unwrap(),
        b"conteudo"
    );
    assert!(dest.join("solto.txt").exists());
}

#[test]
fn move_conflict_rename_keeps_both() {
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("nota.txt"), b"antigo").unwrap();
    fs::write(tmp.path().join("nota.txt"), b"novo").unwrap();
    let res = mv(
        &[tmp.path().join("nota.txt")],
        &dest,
        CopyConflictMode::Rename,
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert_eq!(fs::read(dest.join("nota.txt")).unwrap(), b"antigo");
    let names: Vec<_> = fs::read_dir(&dest)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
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
    let res = mv(std::slice::from_ref(&src), &dest, CopyConflictMode::Replace);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(!src.exists());
    assert_eq!(fs::read(dest.join("pasta/a.txt")).unwrap(), b"novo");
    assert_eq!(fs::read(dest.join("pasta/c.txt")).unwrap(), b"fica");
    assert!(dest.join("pasta/b.txt").exists());
}

#[test]
fn move_replace_handles_git_like_read_only_objects_and_removes_source() {
    use crate::common::set_read_only;
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("GTProcess");
    let src_obj_dir = src.join(".git/objects/01");
    fs::create_dir_all(&src_obj_dir).unwrap();
    let obj_name = "371afe620de4f4d31d7630b9b11beeddadca25";
    let src_obj = src_obj_dir.join(obj_name);
    fs::write(&src_obj, b"blob novo").unwrap();
    set_read_only(&src_obj, true);

    let dest = tmp.path().join("KC3000");
    let dst_obj_dir = dest.join("GTProcess/.git/objects/01");
    fs::create_dir_all(&dst_obj_dir).unwrap();
    let dst_obj = dst_obj_dir.join(obj_name);
    fs::write(&dst_obj, b"blob antigo").unwrap();
    set_read_only(&dst_obj, true);

    // Como `KC3000/GTProcess` já existe, `move_to` usa `copy_then_delete` (mesmo fluxo entre discos).
    let res = mv(std::slice::from_ref(&src), &dest, CopyConflictMode::Replace);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(
        !src.exists(),
        "a pasta de origem deve ser removida por completo"
    );
    assert_eq!(fs::read(&dst_obj).unwrap(), b"blob novo");
    assert_eq!(
        fs::metadata(&dst_obj).unwrap().permissions().mode() & 0o777,
        0o444
    );
    set_read_only(&dst_obj, false);
}

#[test]
fn move_into_itself_or_same_folder_is_refused() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("pasta");
    fs::create_dir_all(src.join("dentro")).unwrap();
    let res = mv(
        std::slice::from_ref(&src),
        &src.join("dentro"),
        CopyConflictMode::Rename,
    );
    assert!(!res.errors.is_empty());
    assert!(src.exists());
    let res = mv(
        std::slice::from_ref(&src),
        tmp.path(),
        CopyConflictMode::Rename,
    );
    assert!(!res.errors.is_empty());
    assert!(src.exists());
}

/// Dois itens com o mesmo nome, vindos de pastas diferentes, mais um conflito de verdade com
/// "Substituir": o segundo não pode passar por cima do que a própria operação acabou de mover.
#[test]
fn move_replace_keeps_both_same_named_items() {
    let tmp = TempDir::new().unwrap();
    let (a, b, dest) = (
        tmp.path().join("a"),
        tmp.path().join("b"),
        tmp.path().join("destino"),
    );
    for dir in [&a, &b, &dest] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(a.join("x.txt"), b"de a").unwrap();
    fs::write(b.join("x.txt"), b"de b").unwrap();
    fs::write(a.join("y.txt"), b"novo").unwrap();
    fs::write(dest.join("y.txt"), b"antigo").unwrap();

    let res = mv(
        &[a.join("x.txt"), b.join("x.txt"), a.join("y.txt")],
        &dest,
        CopyConflictMode::Replace,
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert_eq!(fs::read(dest.join("x.txt")).unwrap(), b"de a");
    assert_eq!(fs::read(dest.join("x (2).txt")).unwrap(), b"de b");
    assert_eq!(fs::read(dest.join("y.txt")).unwrap(), b"novo");
    assert!(!a.join("x.txt").exists() && !b.join("x.txt").exists());
}

#[test]
fn move_mixed_sizes_cancels_before_publication_then_completes_the_inventory() {
    use gt_files::core::operation_progress::{OperationPhase, OperationProgress};

    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("in");
    let dest = tmp.path().join("out");
    let merged = dest.join("in");
    fs::create_dir_all(src.join("a")).unwrap();
    fs::create_dir_all(src.join("b")).unwrap();
    fs::create_dir_all(merged.join("b")).unwrap();
    fs::write(merged.join("b/medium"), b"old").unwrap();
    let files = [
        ("a/empty", 0),
        ("a/short", 4096),
        ("a/long", (3 << 20) + 1),
        ("b/short", 73),
        ("b/medium", (1 << 20) + 19),
    ];
    for (id, (name, size)) in files.iter().enumerate() {
        fs::write(src.join(name), vec![id as u8; *size]).unwrap();
    }
    let paths = std::slice::from_ref(&src);
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let stopped = FileOperationService::move_items(
        paths,
        &dest,
        4,
        8,
        cancel,
        1,
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Copying {
                assert!(matches!(p.copy_workers, Some(1..=5)));
                stop.cancel();
            }
        }),
    );
    assert!(stopped.cancelled);
    assert_eq!(stopped.final_progress.completed_files, 0);
    assert_eq!(fs::read(merged.join("b/medium")).unwrap(), b"old");
    assert!(!merged.join("a/long").exists());
    assert!(files.iter().all(|(path, _)| src.join(path).is_file()));

    let result = mv(paths, &dest, CopyConflictMode::Replace);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let p = result.final_progress;
    assert!(matches!(p.copy_workers, Some(1..=4)));
    assert_eq!(p.completed_files, files.len() as u64);
    assert_eq!(p.completed_directories, 3);
    assert_eq!(
        p.completed_bytes,
        files.iter().map(|(_, n)| *n as u64).sum::<u64>()
    );
    assert_eq!(p.in_flight_bytes, 0);
    assert!(!src.exists());
    for (id, (name, size)) in files.iter().enumerate() {
        assert_eq!(fs::read(merged.join(name)).unwrap(), vec![id as u8; *size]);
    }
}

/// Mover para outra pasta mesclando ("Substituir"): só sai da origem o que foi copiado; um
/// arquivo criado na origem durante a cópia fica lá.
#[test]
fn move_merge_keeps_file_created_during_copy() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem/pacote");
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(dst.join("pacote")).unwrap();
    for i in 0..20 {
        fs::write(src.join(format!("f{i}.txt")), format!("dado {i}")).unwrap();
    }
    let late = src.join("tardio.txt");
    let late2 = late.clone();
    let res = FileOperationService::move_items(
        std::slice::from_ref(&src),
        &dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Copying && !late2.exists() {
                fs::write(&late2, "novo").unwrap();
            }
        }),
    );
    // A pasta de origem não sai (o arquivo novo está nela) e isso é avisado.
    assert_eq!(res.errors.len(), 1, "{:?}", res.errors);
    assert!(
        res.errors[0].contains(&*Path::new("origem").join("pacote").to_string_lossy()),
        "{:?}",
        res.errors
    );
    for i in 0..20 {
        assert_eq!(
            fs::read_to_string(dst.join(format!("pacote/f{i}.txt"))).unwrap(),
            format!("dado {i}")
        );
        assert!(!src.join(format!("f{i}.txt")).exists());
    }
    assert_eq!(fs::read_to_string(&late).unwrap(), "novo");
}

#[test]
fn move_copy_then_delete_emits_syncing_keeps_monotonic_elapsed_and_single_completed() {
    use std::sync::{Arc, Mutex};

    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem/pacote");
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(dst.join("pacote")).unwrap();
    for i in 0..8 {
        fs::write(src.join(format!("a{i}.bin")), vec![i as u8; 4096]).unwrap();
    }
    let seen = Arc::new(Mutex::new(Vec::<OperationProgress>::new()));
    let seen_c = Arc::clone(&seen);
    let res = FileOperationService::move_items(
        std::slice::from_ref(&src),
        &dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(move |p: OperationProgress| seen_c.lock().unwrap().push(p)),
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    let events = seen.lock().unwrap();
    let completed_count = events
        .iter()
        .filter(|p| p.phase == OperationPhase::Completed)
        .count();
    assert_eq!(
        completed_count, 1,
        "Completed só pode ser emitido no fim real da movimentação"
    );
    let syncing_pos = events
        .iter()
        .position(|p| p.phase == OperationPhase::Syncing)
        .expect("Syncing deve aparecer entre a cópia e a remoção das origens");
    let deleting_pos = events
        .iter()
        .position(|p| p.phase == OperationPhase::Deleting)
        .expect("Deleting deve aparecer após Syncing");
    let completed_pos = events
        .iter()
        .position(|p| p.phase == OperationPhase::Completed)
        .unwrap();
    assert!(syncing_pos < deleting_pos && deleting_pos < completed_pos);
    // O cronômetro não pode reiniciar ao passar para a exclusão das origens.
    for pair in events.windows(2) {
        assert!(
            pair[1].elapsed >= pair[0].elapsed,
            "elapsed regrediu: {:?} -> {:?}",
            pair[0].elapsed,
            pair[1].elapsed
        );
    }
}
