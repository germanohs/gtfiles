//! Resultado das cópias: conteúdo, conflitos de nome, permissões e destinos recusados.
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

use crate::common::{copy, delete, mv, sample_tree, set_read_only, symlink};
use gt_files::app::archive::{CompressionFormat, SevenZipIntegration};
use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationProgress, OperationReporter,
};

fn sha256_file(path: &Path) -> Vec<u8> {
    let data = fs::read(path).expect("read file for sha256");
    Sha256::digest(&data).to_vec()
}

#[test]
fn tree_copy_writes_only_after_the_scan_and_matches_the_source() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("source");
    let dst = tmp.path().join("target");
    sample_tree(&src);
    fs::create_dir(&dst).unwrap();

    let prepared = Arc::new(AtomicBool::new(false));
    let dst_check = dst.clone();
    let prep_clone = Arc::clone(&prepared);
    let res = FileOperationService::copy(
        &[src.clone(), src.join("pasta-0/subpasta/arquivo-0.txt")], // overlapping selection normalized!
        &dst,
        8,
        8,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        Some(move |p: OperationProgress| {
            if matches!(p.phase, OperationPhase::Scanning) {
                assert!(
                    fs::read_dir(&dst_check).unwrap().next().is_none(),
                    "No destination writes during Scanning!"
                );
            }
            if p.phase == OperationPhase::Preparing {
                assert_eq!(p.total_files, 60);
                prep_clone.store(true, Ordering::SeqCst);
            }
            if p.phase == OperationPhase::Copying {
                assert!(prep_clone.load(Ordering::SeqCst));
            }
        }),
    );

    assert!(!res.cancelled);
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    assert_eq!(res.final_progress.percent(), 100.0);
    assert_eq!(res.final_progress.completed_files, 60);
    assert_eq!(res.final_progress.in_flight_bytes, 0);

    let copied_root = dst.join("source");
    assert!(copied_root.join("pasta.vazia").is_dir());
    for d in 0..6 {
        for f in 0..10 {
            let rel = format!("pasta-{d}/subpasta/arquivo-{f}.txt");
            assert_eq!(
                sha256_file(&src.join(&rel)),
                sha256_file(&copied_root.join(&rel))
            );
        }
    }
}

#[test]
fn copying_again_keeps_both_folders() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("source");
    let dst = tmp.path().join("target");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    for expected in ["source", "source (2)"] {
        let result = copy(std::slice::from_ref(&src), &dst, CopyConflictMode::Rename);
        assert!(result.errors.is_empty());
        assert!(dst.join(expected).is_dir());
    }
}

#[test]
fn folder_inside_itself_and_the_system_root_are_refused() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("source");
    fs::create_dir(&src).unwrap();
    let inside = src.join("child");
    let result = copy(
        std::slice::from_ref(&src),
        &inside,
        CopyConflictMode::Rename,
    );
    assert_eq!(result.errors.len(), 1);
    assert!(!inside.exists());

    let result = copy(&[PathBuf::from("/")], tmp.path(), CopyConflictMode::Rename);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(result.processed, 0);
}

#[test]
fn replace_merges_folders_and_keeps_the_extra_files() {
    let tmp = TempDir::new().unwrap();
    let merge_src = tmp.path().join("merge-src/pacote");
    let merge_dst = tmp.path().join("merge-dst");
    fs::create_dir_all(merge_src.join("nested")).unwrap();
    fs::create_dir_all(merge_dst.join("pacote/nested")).unwrap();
    fs::write(merge_src.join("shared.txt"), "novo conteúdo").unwrap();
    fs::write(merge_src.join("nested/new.txt"), "arquivo novo").unwrap();
    fs::write(merge_dst.join("pacote/shared.txt"), "antigo").unwrap();
    fs::write(merge_dst.join("pacote/keep.txt"), "preservar").unwrap();

    let merged = copy(
        std::slice::from_ref(&merge_src),
        &merge_dst,
        CopyConflictMode::Replace,
    );
    assert!(merged.errors.is_empty(), "{:?}", merged.errors);
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/shared.txt")).unwrap(),
        "novo conteúdo"
    );
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/keep.txt")).unwrap(),
        "preservar"
    );
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/nested/new.txt")).unwrap(),
        "arquivo novo"
    );
}

#[test]
fn replace_overwrites_read_only_files_like_git_objects_when_folder_is_writable() {
    let tmp = TempDir::new().unwrap();
    let src_repo = tmp.path().join("src/GTProcess");
    let src_obj_dir = src_repo.join(".git/objects/01");
    fs::create_dir_all(&src_obj_dir).unwrap();
    let obj_name = "371afe620de4f4d31d7630b9b11beeddadca25";
    let src_obj = src_obj_dir.join(obj_name);
    fs::write(&src_obj, "objeto git v1").unwrap();
    set_read_only(&src_obj, true);

    let dst_root = tmp.path().join("kc3000");
    fs::create_dir_all(&dst_root).unwrap();

    // Primeira cópia preserva o modo 0444 dos objetos do Git no destino.
    let first = copy(
        std::slice::from_ref(&src_repo),
        &dst_root,
        CopyConflictMode::Rename,
    );
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let dst_obj = dst_root.join("GTProcess/.git/objects/01").join(obj_name);
    assert_eq!(
        fs::metadata(&dst_obj).unwrap().permissions().mode() & 0o777,
        0o444
    );

    // Segunda cópia com Substituir atualiza arquivos 0444 sem erro quando a pasta permite escrita.
    set_read_only(&src_obj, false);
    fs::write(&src_obj, "objeto git v2").unwrap();
    set_read_only(&src_obj, true);

    let second = copy(
        std::slice::from_ref(&src_repo),
        &dst_root,
        CopyConflictMode::Replace,
    );
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert_eq!(fs::read_to_string(&dst_obj).unwrap(), "objeto git v2");
    assert_eq!(
        fs::metadata(&dst_obj).unwrap().permissions().mode() & 0o777,
        0o444
    );

    // Se a própria pasta de destino não permite escrita (0555), o kernel continua bloqueando.
    // SAFETY: `geteuid` não recebe ponteiros e apenas consulta o UID efetivo do processo.
    if unsafe { libc::geteuid() } != 0 {
        let locked_dst = tmp.path().join("locked-dst");
        fs::create_dir_all(&locked_dst).unwrap();
        let locked_file = locked_dst.join("shared.txt");
        fs::write(&locked_file, "protegido pela pasta").unwrap();
        fs::set_permissions(&locked_dst, fs::Permissions::from_mode(0o555)).unwrap();
        let src_shared = tmp.path().join("shared.txt");
        fs::write(&src_shared, "novo").unwrap();

        let denied = copy(&[src_shared], &locked_dst, CopyConflictMode::Replace);
        fs::set_permissions(&locked_dst, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(denied.errors.len(), 1);
        assert_eq!(
            fs::read_to_string(&locked_file).unwrap(),
            "protegido pela pasta"
        );
    }
    set_read_only(&src_obj, false);
    set_read_only(&dst_obj, false);
}

#[test]
fn mixed_batches_replace_read_only_files_even_when_size_and_date_match() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("tree");
    let dest = tmp.path().join("out");
    let merged = dest.join("tree");
    fs::create_dir(&source).unwrap();
    fs::create_dir_all(&merged).unwrap();
    fs::write(merged.join("keep"), b"unrelated").unwrap();
    for i in 0..256 {
        let name = format!("file-{i}");
        let src = source.join(&name);
        fs::write(&src, format!("new-{i}")).unwrap();
        set_read_only(&src, true);
        if i % 2 == 0 {
            let dst = merged.join(name);
            let mut old = fs::File::create(&dst).unwrap();
            write!(old, "old-{i}").unwrap();
            old.set_modified(fs::metadata(&src).unwrap().modified().unwrap())
                .unwrap();
            set_read_only(&dst, true);
        }
    }
    let result = copy(
        std::slice::from_ref(&source),
        &dest,
        CopyConflictMode::Replace,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.final_progress.completed_files, 256);
    assert_eq!(result.final_progress.in_flight_bytes, 0);
    assert_eq!(fs::read_dir(&merged).unwrap().count(), 257);
    assert_eq!(fs::read(merged.join("keep")).unwrap(), b"unrelated");
    for i in 0..256 {
        let path = merged.join(format!("file-{i}"));
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("new-{i}"));
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o444
        );
    }
}

#[test]
fn link_in_the_destination_path_is_refused() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("shared.txt");
    fs::write(&source, "novo conteúdo").unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("sentinel.txt"), "intacto").unwrap();
    let link_dst = tmp.path().join("link-dst");
    symlink(&outside, &link_dst).unwrap();
    let link_res = copy(
        std::slice::from_ref(&source),
        &link_dst,
        CopyConflictMode::Replace,
    );
    assert!(!link_res.errors.is_empty());
    assert!(!outside.join("shared.txt").exists());
}

/// O `/proc` informa zero bytes e mesmo assim entrega dados, como alguns servidores montados.
#[test]
fn a_file_with_more_data_than_its_reported_size_is_never_a_successful_copy() {
    let source = PathBuf::from("/proc/version");
    assert_eq!(fs::metadata(&source).unwrap().len(), 0);
    assert!(!fs::read(&source).unwrap().is_empty());
    let tmp = TempDir::new().unwrap();
    let result = copy(&[source], tmp.path(), CopyConflictMode::Rename);
    assert_eq!(result.errors.len(), 1, "{:?}", result.errors);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

/// Pasta só do dono (0700) continua só do dono na cópia.
#[test]
fn copied_private_folder_keeps_owner_only_mode() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("privada");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), "x").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).unwrap();
    let dst = tmp.path().join("destino");
    fs::create_dir(&dst).unwrap();
    // No Linux a pasta nova herda o setgid da mãe (pasta de grupo), e ele fica.
    let setgid = 0o2000;
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755 | setgid)).unwrap();
    let res = copy(std::slice::from_ref(&src), &dst, CopyConflictMode::Rename);
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    let mode = fs::metadata(dst.join("privada"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o700 | setgid);
}

#[test]
fn replace_cannot_overwrite_another_selected_source() {
    let tmp = TempDir::new().unwrap();
    let incoming = tmp.path().join("in/a");
    let dest = tmp.path().join("out");
    fs::create_dir_all(incoming.join("b")).unwrap();
    fs::create_dir_all(dest.join("a/b")).unwrap();
    fs::write(incoming.join("b/file"), b"new").unwrap();
    let selected = dest.join("a/b/file");
    fs::write(&selected, b"original").unwrap();
    let result = copy(
        &[incoming, selected.clone()],
        &dest,
        CopyConflictMode::Replace,
    );
    assert_eq!(result.final_progress.errors, 1);
    assert_eq!(fs::read(selected).unwrap(), b"original");
    assert_eq!(fs::read(dest.join("file")).unwrap(), b"original");
}

#[test]
fn empty_paths_never_select_the_working_directory() {
    // Um processo separado mantém a pasta de trabalho dos demais testes intacta.
    const CHILD: &str = "GT_TEST_EMPTY_PATHS_DIR";
    let Some(dir) = std::env::var_os(CHILD) else {
        let temp = TempDir::new().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "copy::empty_paths_never_select_the_working_directory",
            ])
            .env(CHILD, temp.path())
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read(temp.path().join("item")).unwrap(), b"ok");
        return;
    };
    assert_eq!(
        fs::canonicalize(dir).unwrap(),
        fs::canonicalize(".").unwrap()
    );
    assert!(fs::read_dir(".").unwrap().next().is_none());
    let file = PathBuf::from("item");
    let dest = Path::new("dest");
    fs::write(&file, b"ok").unwrap();
    fs::create_dir(dest).unwrap();
    let paths = [file.clone(), PathBuf::new()];
    let mode = CopyConflictMode::Rename;
    for result in [
        copy(&paths, dest, mode),
        copy(&paths[..1], Path::new(""), mode),
        mv(&paths, dest, mode),
        delete(&paths),
    ] {
        assert_eq!(result.processed, 0);
        assert_eq!(result.final_progress.errors, 1);
        assert_eq!(result.errors.len(), 1);
    }
    assert!(SevenZipIntegration::suggest_archive_path(&paths, CompressionFormat::Zip).is_err());
    assert_eq!(fs::read_dir(dest).unwrap().count(), 0);
}

#[test]
fn progress_reaches_100_only_when_the_copy_is_complete() {
    let metrics = OperationMetrics::new();
    metrics.found_file(4_000_000, "large.dat");
    metrics.set_phase(OperationPhase::Copying);
    metrics.written(1_000_000);
    let s1 = metrics.snapshot();
    assert!((s1.percent() - 25.0).abs() < 0.01);
    assert!(!s1.is_finishing_write());
    metrics.written(3_000_000);
    let finishing = metrics.snapshot();
    assert!(finishing.is_finishing_write());
    assert!(finishing.percent() < 100.0);
    metrics.complete_file(4_000_000, false);
    assert!(!metrics.snapshot().is_finishing_write());
    assert!((metrics.snapshot().percent() - 99.9).abs() < 0.01);
    metrics.set_phase(OperationPhase::Completed);
    assert_eq!(metrics.snapshot().percent(), 100.0);
}

#[test]
fn reporter_delivers_the_progress() {
    let metrics = Arc::new(OperationMetrics::new());
    let reports = Arc::new(Mutex::new(Vec::new()));
    let rep_c = Arc::clone(&reports);
    let mut reporter = OperationReporter::start(
        Arc::clone(&metrics),
        Some(Arc::new(move |p| rep_c.lock().unwrap().push(p))),
        1,
    );
    reporter.stop();
    assert!(!reports.lock().unwrap().is_empty());
}

#[test]
fn small_pool_and_mixed_batches_preserve_content_metadata_and_exact_totals() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem_lote");
    let dst = tmp.path().join("destino_lote");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();

    // 256 arquivos pequenos distribuídos em 8 pastas (aciona o pool de pequenos >= 128).
    let mut expected_bytes = 0u64;
    for d in 0..8 {
        let dir = src.join(format!("sub_{d:02}"));
        fs::create_dir(&dir).unwrap();
        for f in 0..32 {
            let p = dir.join(format!("item_{f:02}.bin"));
            let data = vec![((d * 31 + f * 7) & 0xff) as u8; ((f + 1) * 256) as usize];
            expected_bytes += data.len() as u64;
            fs::write(&p, &data).unwrap();
            if f == 0 {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
            }
        }
    }
    // Um arquivo grande de 18 MiB junto dos pequenos (aciona modo misto Banda + IOPS).
    let big_len: usize = 18 << 20;
    let big_data: Vec<u8> = (0..big_len)
        .map(|i| (i.wrapping_mul(13) & 0xff) as u8)
        .collect();
    fs::write(src.join("grande.bin"), &big_data).unwrap();
    expected_bytes += big_len as u64;

    let res = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src),
        &dst,
        8,
        8,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    assert!(!res.cancelled);
    assert_eq!(res.final_progress.total_files, 257);
    assert_eq!(res.final_progress.completed_files, 257);
    assert_eq!(res.final_progress.completed_bytes, expected_bytes);
    assert_eq!(res.final_progress.percent(), 100.0);

    let out_root = dst.join("origem_lote");
    assert_eq!(fs::read(out_root.join("grande.bin")).unwrap(), big_data);
    for d in 0..8 {
        let dir = out_root.join(format!("sub_{d:02}"));
        for f in 0..32 {
            let p = dir.join(format!("item_{f:02}.bin"));
            let expected = vec![((d * 31 + f * 7) & 0xff) as u8; ((f + 1) * 256) as usize];
            assert_eq!(fs::read(&p).unwrap(), expected);
            if f == 0 {
                assert_eq!(
                    fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                    0o640
                );
            }
        }
    }
}
