use std::fs;
use std::sync::mpsc;
use std::time::Instant;

use super::*;
use crate::app::folder_stats::FolderScanState;

fn finish(window: &mut PropertiesWindow) {
    let ctx = egui::Context::default();
    let limit = Instant::now() + Duration::from_secs(5);
    while window.is_running() {
        window.poll(&ctx);
        assert!(Instant::now() < limit, "a janela ainda aguarda a leitura");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn loaded(window: &PropertiesWindow) -> &Properties {
    let Request::Done(Ok(props)) = &window.metadata else {
        panic!("faltam os metadados");
    };
    props
}

#[test]
fn arquivo_criado_depois_de_abrir_a_janela_entra_na_leitura() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("teste.txt");
    let mut window = PropertiesWindow::new(1, vec![path.clone()], 2);
    assert!(matches!(window.metadata, Request::Idle));
    fs::write(&path, b"abc").unwrap();
    finish(&mut window);
    let props = loaded(&window);
    assert_eq!(props.action_path(), Some((path.as_path(), false)));
    assert_eq!((props.files, props.bytes), (1, 3));
    assert!(window.scan.is_none());

    fs::remove_file(&path).unwrap();
    let mut second = PropertiesWindow::new(2, vec![path], 2);
    finish(&mut second);
    assert!(matches!(second.metadata, Request::Done(Err(_))));
    assert_eq!(loaded(&window).bytes, 3);
}

#[test]
fn totais_da_selecao_somam_avulsos_e_subpastas_e_avisam_sobre_falhas() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pasta");
    let file = dir.path().join("arquivo");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("sub/outro"), b"123").unwrap();
    fs::write(&file, b"45").unwrap();
    let mut window = PropertiesWindow::new(1, vec![folder, file, dir.path().join("ausente")], 2);
    finish(&mut window);
    let props = loaded(&window);
    assert_eq!(props.count, 3);
    assert!(props.warning.as_ref().unwrap().contains("ausente"));
    let stats = window.scan.as_ref().unwrap().latest.as_ref().unwrap();
    assert_eq!(stats.state, FolderScanState::Completed);
    assert_eq!((stats.files, stats.folders, stats.bytes), (2, 1, 5));
}

#[test]
fn aba_de_compartilhamento_aguarda_os_metadados_e_fechar_cancela() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = PropertiesWindow::new(1, vec![dir.path().to_owned()], 2);
    window.select_share_tab(true);
    finish(&mut window);
    assert_eq!(window.tab, usize::from(crate::platform::samba::AVAILABLE));
    assert!(window.show_share_status);
    let cancel = window.cancel.clone();
    drop(window);
    assert!(cancel.is_cancelled());
}

#[test]
fn fechar_antes_da_resposta_descarta_o_resultado_sem_esperar() {
    let (tx, rx) = mpsc::channel();
    let mut window = PropertiesWindow::new(1, Vec::new(), 2);
    window.source = None;
    window.metadata = Request::Pending(rx);
    let cancel = window.cancel.clone();
    window.poll(&egui::Context::default());
    assert!(window.is_running());
    drop(window);
    assert!(cancel.is_cancelled());
    assert!(tx.send(Ok(Properties::default())).is_err());
}

#[cfg(unix)]
#[test]
fn link_de_pasta_exibe_destino_sem_varrer_ou_compartilhar() {
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("atalho");
    std::os::unix::fs::symlink(".", &link).unwrap();
    let mut window = PropertiesWindow::new(1, vec![link], 2);
    window.select_share_tab(false);
    finish(&mut window);
    assert_eq!(loaded(&window).symlink_target.as_deref(), Some("."));
    assert!(window.scan.is_none());
    assert_eq!(window.tab, 0);
}

#[test]
fn volume_montado_consulta_espaco_sem_varrer_pastas() {
    let dir = tempfile::tempdir().unwrap();
    let volume = StorageVolume {
        display_name: "Teste".into(),
        short_label: "Teste".into(),
        device_path: None,
        parent_disk: None,
        mount_point: Some(dir.path().to_owned()),
        fs_type: "teste".into(),
        size_bytes: 0,
        is_removable: false,
        is_system_root: false,
        is_encrypted: false,
        tooltip: String::new(),
    };
    let mut window = PropertiesWindow::new_volume(1, volume);
    assert!(matches!(window.metadata, Request::Idle));
    finish(&mut window);
    let props = loaded(&window);
    assert!(props.volume.as_ref().unwrap().space.is_some());
    assert!(window.scan.is_none());
    assert_eq!(props.action_path(), Some((dir.path(), true)));
}
