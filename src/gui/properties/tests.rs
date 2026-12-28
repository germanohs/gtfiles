use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{fs, thread};

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::*;
use crate::app::folder_stats::FolderScanState;
use crate::gui::app::tests::{Folder, command, open, press, row_of, settle};

const ALT: Mods = Mods {
    alt: true,
    ..Mods::NONE
};

fn window(paths: Vec<PathBuf>) -> PropertiesWindow {
    PropertiesWindow::new(1, Source::Selection(paths), 2, [0.0; 2])
}

/// Ainda falta ler alguma coisa.
fn running(window: &PropertiesWindow) -> bool {
    let reading = |s: &FolderScan| {
        s.latest
            .as_ref()
            .is_none_or(|s| s.state == FolderScanState::Reading)
    };
    window.source.is_some()
        || window.metadata.pending()
        || window
            .scan
            .as_ref()
            .is_some_and(|s| s.error().is_none() && reading(s))
}

fn finish(window: &mut PropertiesWindow) {
    let waker: Waker = std::sync::Arc::new(|| {});
    let limit = Instant::now() + Duration::from_secs(5);
    while running(window) {
        window.poll(&waker);
        assert!(Instant::now() < limit, "a janela ainda aguarda a leitura");
        thread::sleep(Duration::from_millis(1));
    }
}

fn loaded(window: &PropertiesWindow) -> &Properties {
    let Request::Done(Ok(props)) = &window.metadata else {
        panic!("faltam os metadados");
    };
    props
}

fn volume(mount_point: Option<&Path>) -> StorageVolume {
    StorageVolume {
        display_name: "Teste".into(),
        short_label: "Teste".into(),
        device_path: Some("/dev/teste1".into()),
        parent_disk: None,
        mount_point: mount_point.map(Path::to_owned),
        fs_type: "teste".into(),
        size_bytes: 0,
        is_removable: false,
        is_system_root: false,
        is_encrypted: false,
        tooltip: String::new(),
    }
}

#[test]
fn arquivo_criado_depois_de_abrir_a_janela_entra_na_leitura() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("teste.txt");
    let mut first = window(vec![path.clone()]);
    assert!(matches!(first.metadata, Request::Idle));
    fs::write(&path, b"abc").unwrap();
    finish(&mut first);
    let props = loaded(&first);
    assert_eq!(props.action_path(), Some((path.as_path(), false)));
    assert_eq!((props.files, props.bytes), (1, 3));
    assert!(first.scan.is_none());

    fs::remove_file(&path).unwrap();
    let mut second = window(vec![path]);
    finish(&mut second);
    assert!(matches!(second.metadata, Request::Done(Err(_))));
    assert_eq!(loaded(&first).bytes, 3);
}

#[test]
fn totais_da_selecao_somam_avulsos_e_subpastas_e_avisam_sobre_falhas() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pasta");
    let file = dir.path().join("arquivo");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("sub/outro"), b"123").unwrap();
    fs::write(&file, b"45").unwrap();
    let mut window = window(vec![folder, file, dir.path().join("ausente")]);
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
    let waker: Waker = std::sync::Arc::new(|| {});
    let dir = tempfile::tempdir().unwrap();
    let mut window = window(vec![dir.path().to_owned()]);
    window.pick_tab(true, &waker);
    assert!(!window.sharing);
    finish(&mut window);
    window.pick_tab(true, &waker);
    assert_eq!(window.sharing, crate::platform::samba::AVAILABLE);
    let cancel = window.cancel.clone();
    drop(window);
    assert!(cancel.is_cancelled());
}

#[test]
fn fechar_antes_da_resposta_descarta_o_resultado_sem_esperar() {
    let waker: Waker = std::sync::Arc::new(|| {});
    let (tx, rx) = mpsc::channel();
    let mut window = window(Vec::new());
    window.source = None;
    window.metadata = Request::Pending(rx);
    let cancel = window.cancel.clone();
    window.poll(&waker);
    assert!(window.metadata.pending());
    drop(window);
    assert!(cancel.is_cancelled());
    assert!(tx.send(Ok(Properties::default())).is_err());
}

#[test]
fn link_de_pasta_exibe_destino_sem_varrer_ou_compartilhar() {
    let waker: Waker = std::sync::Arc::new(|| {});
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("atalho");
    std::os::unix::fs::symlink(".", &link).unwrap();
    let mut window = window(vec![link]);
    finish(&mut window);
    window.pick_tab(true, &waker);
    assert_eq!(loaded(&window).symlink_target.as_deref(), Some("."));
    assert!(window.scan.is_none());
    assert!(!window.sharing);
}

#[test]
fn volume_montado_consulta_espaco_sem_varrer_pastas() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source::Volume(volume(Some(dir.path())));
    let mut window = PropertiesWindow::new(1, source, 0, [0.0; 2]);
    assert!(matches!(window.metadata, Request::Idle));
    finish(&mut window);
    let props = loaded(&window);
    assert!(props.volume.as_ref().unwrap().space.is_some());
    assert!(window.scan.is_none());
    assert_eq!(props.action_path(), Some((dir.path(), true)));
}

#[test]
fn titulo_encurta_o_nome_comprido_sem_partir_letras() {
    let titled = |name: &str| {
        let mut volume = volume(None);
        volume.display_name = name.into();
        let volume = data::VolumeProps {
            volume,
            space: None,
        };
        let props = Properties {
            volume: Some(volume),
            ..Default::default()
        };
        props.title()
    };
    assert_eq!(
        titled(&"é".repeat(32)),
        format!("Propriedades — {}", "é".repeat(32))
    );
    let long = format!("{}{}.tar.gz", "é".repeat(20), "x".repeat(40));
    assert_eq!(
        titled(&long),
        format!("Propriedades — {}…xxxx.tar.gz", "é".repeat(20))
    );
}

/// Espera o que as janelas abertas leem.
pub(in crate::gui) fn wait(rt: &mut Runtime<GtApp>) {
    let limit = Instant::now() + Duration::from_secs(10);
    rt.frame(1.0 / 60.0);
    while rt.state.properties.windows.iter().any(running) {
        assert!(Instant::now() < limit, "a janela ainda aguarda a leitura");
        thread::sleep(Duration::from_millis(2));
        rt.frame(1.0 / 60.0);
    }
    rt.settle_all();
}

fn ids(rt: &Runtime<GtApp>) -> Vec<u64> {
    let windows = &rt.state.properties.windows;
    windows.iter().map(|w| w.id).collect()
}

#[test]
fn varias_janelas_ficam_abertas_e_fecham_uma_a_uma_com_esc() {
    let dir = Folder::new("props-varias");
    fs::write(dir.0.join("a.txt"), b"abc").unwrap();
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    press(&mut rt, Key::Enter, ALT);
    wait(&mut rt);
    assert_eq!(ids(&rt), [0]);
    assert_eq!(rt.state.properties.focused, Some(0));

    // Sem bloquear: a lista ao lado ainda recebe o clique e o atalho.
    let ([left, top, ..], _) = rt.presented("list-scroll/rows/i0").unwrap();
    rt.pointer_move(left + 20.0, top + 10.0);
    rt.pointer_down(left + 20.0, top + 10.0);
    rt.pointer_up(left + 20.0, top + 10.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.properties.focused, None);
    press(&mut rt, Key::Enter, ALT);
    wait(&mut rt);
    assert_eq!(ids(&rt), [0, 1]);
    assert_eq!(rt.state.properties.focused, Some(1));
    let [first, second] = &rt.state.properties.windows[..] else {
        panic!("faltam janelas");
    };
    assert_ne!(first.at, second.at);
    assert_eq!(loaded(second).title(), "Propriedades — a.txt");

    press(&mut rt, Key::Escape, Mods::NONE);
    rt.frame(1.0 / 60.0);
    assert_eq!(ids(&rt), [0]);
    assert_eq!(rt.state.properties.focused, Some(0));
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.frame(1.0 / 60.0);
    assert!(ids(&rt).is_empty());
    assert!(!rt.state.properties.has_focus());
}

#[test]
fn arrastar_pelo_titulo_move_e_traz_para_a_frente() {
    let dir = Folder::new("props-arraste");
    let mut rt = open(&dir.0, (1200.0, 800.0), false);
    rt.update(|s, _| {
        s.open_properties(Vec::new());
        s.open_properties(Vec::new());
    });
    wait(&mut rt);
    assert_eq!(ids(&rt), [0, 1]);
    let before = rt.state.properties.windows[0].at;
    let ([left, top, ..], _) = rt.presented("props-0-dialog").unwrap();
    // A beirada que a outra janela, mais à direita, não cobre.
    let (x, y) = (left + 10.0, top + 30.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    for step in 1u8..=8 {
        rt.pointer_move(x - f32::from(step) * 10.0, y + f32::from(step) * 5.0);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x - 80.0, y + 40.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(ids(&rt), [1, 0], "a janela arrastada vem para a frente");
    let after = rt.state.properties.windows[1].at;
    assert_eq!(after[0], before[0] - 80.0);
    assert!(after[1] > before[1]);
}

#[test]
fn parar_o_calculo_mantem_a_janela_e_sair_cancela_todas() {
    let dir = Folder::new("props-parar");
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    rt.update(|s, _| {
        s.open_properties(Vec::new());
        s.open_properties(Vec::new());
    });
    wait(&mut rt);
    // Uma soma que ainda não terminou.
    rt.update(|s, _| {
        let window = &mut s.properties.windows[1];
        window.scan.as_mut().unwrap().latest = None;
    });
    rt.frame(1.0 / 60.0);
    rt.click("stop-scan");
    let cancelled = |rt: &Runtime<GtApp>| -> Vec<bool> {
        let windows = &rt.state.properties.windows;
        windows.iter().map(|w| w.cancel.is_cancelled()).collect()
    };
    assert_eq!(cancelled(&rt), [false, true]);
    rt.state.cancel_properties();
    assert_eq!(cancelled(&rt), [true, true]);
}

#[test]
fn atalhos_nao_agem_na_lista_por_tras_da_janela_em_foco() {
    let dir = Folder::new("props-atalhos");
    fs::write(dir.0.join("a.txt"), b"abc").unwrap();
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    rt.click("list-scroll/rows/i0");
    press(&mut rt, Key::Enter, ALT);
    wait(&mut rt);
    press(&mut rt, Key::Delete, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.modal.is_none());
    assert!(dir.0.join("a.txt").exists());
}

#[test]
fn janelas_sao_acessiveis_nos_dois_temas() {
    for dark in [true, false] {
        let dir = Folder::new("props-a11y");
        fs::create_dir(dir.0.join("sub")).unwrap();
        fs::write(dir.0.join("a.txt"), b"abc").unwrap();
        let mut rt = open(&dir.0, (1200.0, 800.0), dark);
        let audit = |rt: &mut Runtime<GtApp>| -> Vec<String> {
            let options = A11yAuditOptions::new().with_contrast(true);
            let issues = rt.a11y_audit_with(&options);
            issues.iter().map(|issue| format!("{issue:?}")).collect()
        };
        for source in [
            Source::Selection(vec![dir.0.clone()]),
            Source::Selection(vec![dir.0.join("a.txt")]),
            Source::Selection(vec![dir.0.join("ausente")]),
            Source::Volume(volume(Some(&dir.0))),
            Source::Volume(volume(None)),
        ] {
            rt.update(|s, _| {
                s.properties = PropertiesState::default();
                s.properties.open(source, 2);
            });
            wait(&mut rt);
            let issues = audit(&mut rt);
            assert!(issues.is_empty(), "tema escuro: {dark}\n{issues:#?}");
        }
    }
}

#[test]
fn copia_o_nome_e_os_detalhes_sem_copiar_o_arquivo() {
    let dir = Folder::new("props-copiar");
    let name = "relatório final.txt";
    fs::write(dir.0.join(name), b"abc").unwrap();
    fs::write(dir.0.join("z.txt"), b"").unwrap();
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    let clipboard = kit_rune::rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    rt.click(&row_of(&rt, name));
    press(&mut rt, Key::Enter, ALT);
    wait(&mut rt);

    let ([left, top, width, height], _) = rt.presented("property-name").unwrap();
    let y = top + height / 2.0;
    rt.pointer_move(left + 1.0, y);
    rt.pointer_down(left + 1.0, y);
    rt.pointer_move(left + width - 2.0, y);
    rt.pointer_up(left + width - 2.0, y);
    rt.frame(1.0 / 60.0);
    command(&mut rt, 'c');
    assert_eq!(clipboard.text().unwrap().as_str(), name);
    assert!(rt.state.properties.has_focus());

    command(&mut rt, 'a');
    command(&mut rt, 'c');
    let all = clipboard.text().unwrap();
    assert!(all.contains(name));
    assert!(all.contains(dir.0.to_str().unwrap()));
    assert!(all.contains("3 bytes"));
    assert_eq!(rt.state.selected_paths(), [dir.0.join(name)]);
}

#[test]
fn selecionar_tudo_copia_os_dados_da_pasta_ou_unidade_em_foco() {
    let dir = Folder::new("props-dados");
    fs::write(dir.0.join("exemplo.txt"), b"abc").unwrap();
    let mut rt = open(&dir.0, (1200.0, 800.0), false);
    let clipboard = kit_rune::rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    for (source, expected) in [
        (Source::Selection(vec![dir.0.clone()]), "3 bytes"),
        (Source::Volume(volume(None)), "/dev/teste1"),
    ] {
        rt.update(|s, _| s.properties.open(source, 2));
        wait(&mut rt);
        rt.click("property-name");
        command(&mut rt, 'a');
        command(&mut rt, 'c');
        let text = clipboard.text().unwrap();
        assert!(text.contains(expected), "{text:?}");
        assert!(!text.contains("Compartilhar"));
        press(&mut rt, Key::Escape, Mods::NONE);
        wait(&mut rt);
    }
}
