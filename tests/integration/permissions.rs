//! Alterações de permissões em uma árvore de teste, sem privilégios especiais.
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::Arc;

use gt_files::app::file_operations::{
    FileOperationService, PermissionBits, PermissionChange, PermissionTarget,
};
use gt_files::core::operation_progress::{CancelToken, OperationPhase};
use gt_files::core::settings::OperationProfile;
use tempfile::tempdir;

fn service() -> FileOperationService {
    FileOperationService {
        profile: OperationProfile {
            scanners: 4,
            workers: 4,
            refresh_interval_seconds: 1,
        },
        continuous_write: false,
    }
}

fn target(p: &Path) -> PermissionTarget {
    PermissionTarget::from_metadata(p.to_owned(), &fs::symlink_metadata(p).unwrap()).unwrap()
}

fn set(p: &Path, mode: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(p: &Path) -> u32 {
    fs::symlink_metadata(p).unwrap().permissions().mode() & 0o7777
}

#[test]
fn usuario_grupo_outros_preservam_bits_nao_editados_e_o_conteudo() {
    let dir = tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    for file in [&a, &b] {
        fs::write(file, "dados").unwrap();
    }
    set(&a, 0o640);
    set(&b, 0o755);
    set(dir.path(), 0o1755);
    let change = PermissionChange {
        files: PermissionBits {
            mask: 0o124,
            value: 0o120,
        },
        folders: PermissionBits {
            mask: 0o007,
            value: 0,
        },
        recursive: false,
    };
    let result = service().change_permissions(
        &[target(dir.path()), target(&a), target(&b)],
        change,
        &CancelToken::new(),
        None,
    );
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(result.processed, 3);
    assert_eq!(mode(&a), 0o760);
    assert_eq!(mode(&b), 0o771);
    assert_eq!(mode(dir.path()), 0o1750);
    assert_eq!(fs::read_to_string(a).unwrap(), "dados");
}

#[test]
fn recursao_opcional_separa_arquivos_de_pastas_e_nao_segue_links() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("pasta");
    let sub = root.join("filha");
    let file = sub.join("a");
    let outside = dir.path().join("fora");
    fs::create_dir_all(&sub).unwrap();
    fs::write(&file, "").unwrap();
    fs::write(&outside, "").unwrap();
    set(&file, 0o600);
    set(&outside, 0o640);
    set(&sub, 0o750);
    symlink(&outside, root.join("atalho")).unwrap();
    symlink(dir.path(), sub.join("ciclo")).unwrap();
    // O caminho de bind precisa caber em sun_path, mesmo com TMPDIR longo.
    let folder = fs::File::open(&sub).unwrap();
    let _listener = std::os::unix::net::UnixListener::bind(format!(
        "/proc/self/fd/{}/servico.sock",
        folder.as_raw_fd()
    ))
    .unwrap();
    let socket = sub.join("servico.sock");
    let socket_mode = mode(&socket);
    let mut edit = PermissionChange {
        files: PermissionBits {
            mask: 0o777,
            value: 0o644,
        },
        folders: PermissionBits {
            mask: 0o777,
            value: 0o700,
        },
        recursive: false,
    };
    let cancel = CancelToken::new();
    let r = service().change_permissions(&[target(&root)], edit, &cancel, None);
    assert_eq!(r.processed, 1);
    assert_eq!(mode(&sub), 0o750);
    assert_eq!(mode(&file), 0o600);
    edit.recursive = true;
    let r = service().change_permissions(
        &[target(&root), target(&file), target(&sub)],
        edit,
        &cancel,
        None,
    );
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.processed, 3);
    assert_eq!(mode(&sub), 0o700);
    assert_eq!(mode(&file), 0o644);
    assert_eq!(mode(&outside), 0o640);
    assert_eq!(mode(&socket), socket_mode);
    assert_eq!(r.final_progress.percent(), 100.0);
}

#[test]
fn cancelar_no_fim_da_leitura_deixa_a_arvore_intacta() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("arq");
    fs::write(&file, "").unwrap();
    set(&file, 0o600);
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let edit = PermissionChange {
        files: PermissionBits {
            mask: 0o777,
            value: 0o444,
        },
        recursive: true,
        ..Default::default()
    };
    let r = service().change_permissions(
        &[target(dir.path())],
        edit,
        &cancel,
        Some(Arc::new(move |p| {
            if p.phase == OperationPhase::ChangingPermissions {
                stop.cancel();
            }
        })),
    );
    assert!(r.cancelled);
    assert_eq!(r.processed, 0);
    assert_eq!(mode(&file), 0o600);
}

#[test]
fn troca_por_link_entre_leitura_e_aplicacao_nao_muda_o_destino() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("arquivo");
    let outside = dir.path().join("fora");
    fs::write(&file, "").unwrap();
    fs::write(&outside, "").unwrap();
    set(&outside, 0o600);
    let original = target(&file);
    fs::remove_file(&file).unwrap();
    symlink(&outside, &file).unwrap();
    assert!(
        PermissionTarget::from_metadata(file.clone(), &fs::symlink_metadata(&file).unwrap())
            .is_none()
    );
    let edit = PermissionChange {
        files: PermissionBits {
            mask: 0o777,
            value: 0o644,
        },
        ..Default::default()
    };
    let r = service().change_permissions(&[original], edit, &CancelToken::new(), None);
    assert_eq!(r.final_progress.errors, 1);
    assert_eq!(r.processed, 0);
    assert_eq!(mode(&outside), 0o600);
}

#[test]
fn retira_a_passagem_nas_pastas_so_depois_de_tratar_os_filhos() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempdir().unwrap();
    let sub = dir.path().join("pasta/sub");
    fs::create_dir_all(&sub).unwrap();
    let file = sub.join(std::ffi::OsStr::from_bytes(b"nome-\xff"));
    fs::write(&file, "teste").unwrap();
    set(&file, 0);
    let edit = PermissionChange {
        files: PermissionBits {
            mask: 0o400,
            value: 0o400,
        },
        folders: PermissionBits {
            mask: 0o777,
            value: 0o600,
        },
        recursive: true,
    };
    let r = service().change_permissions(&[target(dir.path())], edit, &CancelToken::new(), None);
    for d in [dir.path(), sub.parent().unwrap(), &sub] {
        let result = mode(d);
        set(d, 0o700);
        assert_eq!(result, 0o600);
    }
    assert_eq!(r.processed, 4);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(mode(&file), 0o400);
    assert_eq!(fs::read_to_string(&file).unwrap(), "teste");
}

#[test]
fn troca_de_arquivo_durante_operacao_nao_impede_os_demais_itens() {
    let dir = tempdir().unwrap();
    let moved = dir.path().join("anterior");
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    for file in [&a, &b] {
        fs::write(file, "").unwrap();
        set(file, 0o600);
    }
    let edit = PermissionChange {
        files: PermissionBits {
            mask: 0o004,
            value: 0o004,
        },
        recursive: true,
        ..Default::default()
    };
    let path = a.clone();
    let backup = moved.clone();
    let r = service().change_permissions(
        &[target(dir.path())],
        edit,
        &CancelToken::new(),
        Some(Arc::new(move |p| {
            if p.phase == OperationPhase::ChangingPermissions && !backup.exists() {
                fs::rename(&path, &backup).unwrap();
                fs::write(&path, "substituto").unwrap();
                set(&path, 0o640);
            }
        })),
    );
    assert_eq!(r.processed, 1);
    assert_eq!(r.final_progress.errors, 1);
    assert_eq!(r.errors.len(), 1);
    assert_eq!(mode(&moved), 0o600);
    assert_eq!(mode(&a), 0o640);
    assert_eq!(mode(&b), 0o604);
}

#[test]
fn somente_os_bits_marcados_substituem_o_valor_atual_do_arquivo() {
    let dir = tempdir().unwrap();
    let item = dir.path().join("exemplo");
    fs::write(&item, "").unwrap();
    set(&item, 0o600);
    let original = target(&item);
    set(&item, 0o751);
    let change = PermissionChange {
        files: PermissionBits {
            mask: 0o7020,
            value: 0o7777,
        },
        ..Default::default()
    };
    let r = service().change_permissions(
        &[original.clone(), original],
        change,
        &CancelToken::new(),
        None,
    );
    assert!(r.errors.is_empty());
    assert_eq!(r.processed, 1);
    assert_eq!(mode(&item), 0o771);
}
