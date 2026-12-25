//! Resultado das cópias: conteúdo, conflitos de nome, permissões e destinos recusados.
use sha2::{Digest, Sha256};
use std::fs;
#[cfg(unix)]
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
fn replace_refuses_a_read_only_destination() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("shared.txt");
    fs::write(&source, "novo conteúdo").unwrap();
    let ro_dst = tmp.path().join("ro-dst");
    fs::create_dir_all(&ro_dst).unwrap();
    let ro_file = ro_dst.join("shared.txt");
    fs::write(&ro_file, "protegido").unwrap();
    set_read_only(&ro_file, true);
    let ro_res = copy(&[source], &ro_dst, CopyConflictMode::Replace);
    assert_eq!(ro_res.errors.len(), 1);
    assert_eq!(fs::read_to_string(&ro_file).unwrap(), "protegido");
    set_read_only(&ro_file, false);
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

/// Pasta só do dono (0700) continua só do dono na cópia.
#[cfg(unix)]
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
    let setgid = if cfg!(target_os = "linux") { 0o2000 } else { 0 };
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

#[cfg(target_os = "macos")]
#[test]
fn macos_preserves_application_bundles_and_volume_roots() {
    use gt_files::core::paths::is_filesystem_root;
    for path in ["/", "/Volumes", "/Volumes/Backup", "/volumes/Externo/./"] {
        assert!(is_filesystem_root(Path::new(path)));
    }
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("testes");
    let dst = tmp.path().join("saida");
    let app = src.join("Editor.app");
    let contents = app.join("Contents");
    fs::create_dir_all(&contents).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(contents.join("Info.plist"), "aplicativo").unwrap();
    fs::write(contents.join("dados"), "preservar").unwrap();
    symlink("dados", contents.join("atalho")).unwrap();
    let copy = copy(std::slice::from_ref(&src), &dst, CopyConflictMode::Rename);
    assert!(!copy.errors.is_empty());
    assert!(!dst.join("testes/Editor.app").exists());
    let delete = delete(std::slice::from_ref(&app));
    assert!(!delete.errors.is_empty());
    assert_eq!(
        fs::read_to_string(contents.join("atalho")).unwrap(),
        "preservar"
    );
    assert!(contents.join("Info.plist").is_file());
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
