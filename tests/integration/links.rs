//! Links simbólicos: a cópia recria o próprio link, com o mesmo texto, e nunca segue nenhum.
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

use crate::common::{copy, delete, mv, symlink, tree, two_volumes};
use gt_files::app::controller::ExplorerController;
use gt_files::app::file_operations::{
    CopyConflictMode, FileOperationService, PlannedFile, capture_destination_file,
    copy_planned_file,
};
use gt_files::app::state::{Transfer, TransferChange};
use gt_files::core::file_snapshot::FileSnapshot;
use gt_files::core::operation_progress::CancelToken;
use gt_files::platform::copier::NativeCopier;

const LINKS: usize = 5;

/// A pasta com os links e, ao lado, o que nenhuma operação pode tocar.
fn sample(root: &Path) -> (PathBuf, PathBuf) {
    let outside = root.join("fora");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("intacto.txt"), "intacto").unwrap();
    let source = root.join("dados");
    fs::create_dir_all(source.join("sub")).unwrap();
    fs::write(source.join("sub/real.txt"), "conteúdo").unwrap();
    for (name, text) in [
        ("relativo", Path::new("sub/real.txt")),
        ("absoluto", &outside.join("intacto.txt")),
        ("quebrado", Path::new("não/existe")),
        ("pasta", &outside),
        ("sub/ciclo", Path::new("..")),
    ] {
        symlink(text, source.join(name)).unwrap();
    }
    (source, outside)
}

fn link_text(path: impl AsRef<Path>) -> PathBuf {
    fs::read_link(path).unwrap()
}

/// Troca `path` por um link para `text`, com a data de antes. O item antigo só muda de nome: o
/// ext4 daria ao link novo o inode de um que fosse apagado.
fn swap_for_link(path: &Path, text: &str) {
    let old = fs::symlink_metadata(path).unwrap();
    fs::rename(path, path.with_extension("antigo")).unwrap();
    symlink(text, path).unwrap();
    let date = libc::timespec {
        tv_sec: old.mtime(),
        tv_nsec: old.mtime_nsec(),
    };
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    let nofollow = libc::AT_SYMLINK_NOFOLLOW;
    // SAFETY: o caminho termina em NUL e as duas datas vivem durante a chamada.
    let done = unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            name.as_ptr(),
            [date, date].as_ptr(),
            nofollow,
        )
    };
    assert_eq!(done, 0);
}

/// Espera a operação terminar sem ocorrências e devolve o que o desfazer recebe.
fn finish(ctrl: &mut ExplorerController, id: u64) -> Option<TransferChange> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, mut out) = ctrl.poll_events();
        if out.operations_finished.contains(&id) {
            let task = ctrl.state.operation_mut(id).unwrap();
            assert_eq!(task.error_count, 0, "{:?}", task.error_samples);
            return out.transfers.pop();
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn copying_a_folder_recreates_its_links() {
    let tmp = TempDir::new().unwrap();
    let (source, outside) = sample(tmp.path());
    // O bastante para os links passarem também pela fila própria dos arquivos pequenos.
    fs::create_dir(source.join("pequenos")).unwrap();
    for i in 0..160 {
        fs::write(source.join(format!("pequenos/{i}")), i.to_string()).unwrap();
        symlink(i.to_string(), source.join(format!("pequenos/link-{i}"))).unwrap();
    }
    let original = tree(&source);
    let untouched = tree(&outside);
    let same = tmp.path().join("destino");
    fs::create_dir(&same).unwrap();
    let other = two_volumes().map(|(_, second)| second);
    for dest in [Some(same.as_path()), other.as_ref().map(TempDir::path)] {
        let Some(dest) = dest else { continue };
        for workers in [1, 8] {
            let result = FileOperationService::copy::<fn(_)>(
                std::slice::from_ref(&source),
                dest,
                workers,
                workers,
                CancelToken::new(),
                1,
                CopyConflictMode::Rename,
                None,
            );
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            // Sem ocorrências, a cópia pode ser desfeita.
            let [(_, copied)] = result.created.as_slice() else {
                panic!("{:?}", result.created);
            };
            assert_eq!(tree(copied), original);
            let date = |path: PathBuf| fs::symlink_metadata(path).unwrap().modified().unwrap();
            assert_eq!(date(copied.join("quebrado")), date(source.join("quebrado")));
            let p = result.final_progress;
            assert_eq!(p.completed_files, (1 + LINKS + 320) as u64);
            assert_eq!(
                (p.completed_files, p.completed_bytes),
                (p.total_files, p.total_bytes)
            );
            assert_eq!(p.in_flight_bytes, 0);
        }
    }
    assert_eq!(tree(&outside), untouched);
}

#[test]
fn a_selected_link_is_copied_as_a_link() {
    let tmp = TempDir::new().unwrap();
    let (source, outside) = sample(tmp.path());
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    for expected in ["pasta", "pasta (2)"] {
        let result = copy(&[source.join("pasta")], &dest, CopyConflictMode::Rename);
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(link_text(dest.join(expected)), outside);
    }
}

#[test]
fn duplicating_keeps_the_links() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (source, outside) = sample(&root);
    let (original, untouched) = (tree(&source), tree(&outside));
    let link = root.join("atalho");
    symlink("dados", &link).unwrap();
    let mut ctrl = ExplorerController::new();
    let id = ctrl.start_duplicate(vec![source, link]).unwrap();
    finish(&mut ctrl, id);
    assert_eq!(tree(&root.join("dados (2)")), original);
    assert_eq!(link_text(root.join("atalho (2)")), Path::new("dados"));
    assert_eq!(tree(&outside), untouched);
}

#[test]
fn replacing_changes_the_link_and_never_what_it_points_to() {
    let tmp = TempDir::new().unwrap();
    let (source, outside) = sample(tmp.path());
    let untouched = tree(&outside);
    let dest = tmp.path().join("destino");
    let merged = dest.join("dados");
    fs::create_dir_all(merged.join("quebrado")).unwrap();
    // Um link antigo e um arquivo dão lugar ao link novo. Uma pasta não.
    symlink(outside.join("intacto.txt"), merged.join("relativo")).unwrap();
    fs::write(merged.join("absoluto"), "arquivo antigo").unwrap();
    for _ in 0..2 {
        let result = copy(
            std::slice::from_ref(&source),
            &dest,
            CopyConflictMode::Replace,
        );
        assert_eq!(result.errors.len(), 1, "{:?}", result.errors);
        assert!(merged.join("quebrado").is_dir());
        for name in ["relativo", "absoluto", "pasta", "sub/ciclo"] {
            assert_eq!(link_text(merged.join(name)), link_text(source.join(name)));
        }
        assert_eq!(tree(&outside), untouched);
    }
    // Um arquivo comum continua sem passar por cima de um link do destino.
    let file = tmp.path().join("relativo");
    fs::write(&file, "novo").unwrap();
    let result = copy(&[file], &merged, CopyConflictMode::Replace);
    assert_eq!(result.errors.len(), 1, "{:?}", result.errors);
    assert_eq!(
        link_text(merged.join("relativo")),
        Path::new("sub/real.txt")
    );
    let names = fs::read_dir(&merged)
        .unwrap()
        .map(|e| e.unwrap().file_name());
    assert!(
        names
            .into_iter()
            .all(|n| !n.to_string_lossy().ends_with(".tmp"))
    );
}

#[test]
fn moving_between_volumes_takes_the_links_along() {
    let Some((first, second)) = two_volumes() else {
        return;
    };
    let (source, outside) = sample(first.path());
    let (original, untouched) = (tree(&source), tree(&outside));
    let result = mv(
        std::slice::from_ref(&source),
        second.path(),
        CopyConflictMode::Rename,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(tree(&second.path().join("dados")), original);
    assert!(!source.exists());
    assert_eq!(tree(&outside), untouched);

    // A volta e um link escolhido sozinho seguem o mesmo caminho.
    let link = second.path().join("dados/pasta");
    let result = mv(
        std::slice::from_ref(&link),
        first.path(),
        CopyConflictMode::Rename,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(link_text(first.path().join("pasta")), outside);
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(tree(&outside), untouched);
}

#[test]
fn undoing_a_copy_removes_its_links_and_nothing_else() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (source, outside) = sample(&root);
    let (original, untouched) = (tree(&source), tree(&outside));
    let dest = root.join("destino");
    fs::create_dir(&dest).unwrap();
    let mut ctrl = ExplorerController::new();
    let id = ctrl
        .request_transfer(
            vec![source.clone()],
            dest.clone(),
            Transfer::Copy,
            None,
            false,
        )
        .unwrap();
    let Some(TransferChange::Copied { paths, completed }) = finish(&mut ctrl, id) else {
        panic!("a cópia deve poder ser desfeita");
    };
    let id = ctrl.undo_copy(paths, completed).unwrap();
    finish(&mut ctrl, id);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    assert_eq!((tree(&source), tree(&outside)), (original, untouched));
}

/// Regra do manual: a exclusão comum preserva os links e avisa.
#[test]
fn deleting_still_keeps_the_links() {
    let tmp = TempDir::new().unwrap();
    let (source, outside) = sample(tmp.path());
    let untouched = tree(&outside);
    let result = delete(std::slice::from_ref(&source));
    assert!(result.errors.len() >= LINKS, "{:?}", result.errors);
    assert!(!source.join("sub/real.txt").exists());
    assert_eq!(link_text(source.join("pasta")), outside);
    assert_eq!(tree(&outside), untouched);
}

#[test]
fn an_item_swapped_after_the_inventory_is_refused() {
    let tmp = TempDir::new().unwrap();
    let (source, outside) = sample(tmp.path());
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    for name in ["relativo", "sub/real.txt"] {
        let path = source.join(name);
        let target = dest.join("item");
        let plan = PlannedFile {
            source: path.clone(),
            target: Some(target.clone()),
            snapshot: FileSnapshot::from_metadata(&fs::symlink_metadata(&path).unwrap()),
            conflict_mode: CopyConflictMode::Replace,
            existing_target: capture_destination_file(&target).unwrap(),
        };
        // Outro link de mesmo tamanho e data, quebrado, ou um link no lugar do arquivo.
        swap_for_link(&path, "sub/fake.txt");
        let result = copy_planned_file(
            &plan,
            &mut NativeCopier::new(),
            &CancelToken::new(),
            &mut |_| Ok(()),
        );
        assert!(result.is_err(), "{name}");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }
    assert!(outside.join("intacto.txt").is_file());
}
