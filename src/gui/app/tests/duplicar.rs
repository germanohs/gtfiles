use super::*;
use crate::gui::modals::Modal;
use std::fs;

fn duplicate(rt: &mut Runtime<GtApp>) {
    rest(rt);
    rt.click_by_role("menuitem", t!("Duplicar", "Duplicate"));
    settle(rt);
    assert!(rt.state.menu.is_none());
    assert!(rt.state.modal.is_none());
}

#[test]
fn duplicar_usa_o_item_clicado_e_preserva_o_recorte_e_os_nomes_ocupados() {
    let dir = Folder::new("duplicar-arquivo");
    let source = dir.file("edição.final.txt");
    let existing = dir.file("edição.final (2).txt");
    let cut = dir.file("recortado.txt");
    let mut rt = open(&dir.0, (1000.0, 680.0), true);
    rt.update(|s, _| {
        s.ctrl.state.clipboard_paths = vec![cut.clone()];
        s.clipboard_cut = true;
    });
    rt.click(&row_of(&rt, "recortado.txt"));
    let (x, y) = handle_of(&rt, "edição.final.txt");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    duplicate(&mut rt);
    let created = dir.0.join("edição.final (3).txt");
    assert_eq!(fs::read(&created).unwrap(), fs::read(&source).unwrap());
    assert_eq!(
        fs::read_to_string(&existing).unwrap(),
        "edição.final (2).txt"
    );
    assert_eq!(rt.state.ctrl.state.clipboard_paths, [cut]);
    assert!(rt.state.clipboard_cut);
    assert!(rt.take_copy_request().is_none());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 4);

    command(&mut rt, 'z');
    let Some(Modal::ConfirmDelete {
        paths,
        undo_position: Some(_),
        ..
    }) = &rt.state.modal
    else {
        panic!("Ctrl+Z deve pedir confirmação antes de apagar a cópia");
    };
    assert_eq!(paths.as_slice(), std::slice::from_ref(&created));
    // O aviso de conclusão ainda está aberto. Use as coordenadas reais
    // sem adiantar o relógio até que ele desapareça.
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    let (x, y) = rt.find("confirm").unwrap();
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(
        rt.state.modal.is_none(),
        "um aviso não pode bloquear o diálogo"
    );
    assert!(!created.exists());
    assert!(source.is_file() && existing.is_file());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
}

#[test]
fn duplicar_selecao_mista_conserva_subpastas_vazias_e_extensoes() {
    let dir = Folder::new("duplicar-varios");
    let folder = dir.folder("projeto.v2");
    fs::create_dir(folder.join("vazia")).unwrap();
    fs::write(folder.join("interno.txt"), b"teste").unwrap();
    dir.file("LEIAME");
    dir.file("foto.png");
    let mut rt = open(&dir.0, (1000.0, 760.0), false);
    command(&mut rt, 'a');
    assert_eq!(rt.state.selected.len(), 3);
    press(&mut rt, Key::ContextMenu, Mods::NONE);
    assert!(rt.state.menu.is_some());
    duplicate(&mut rt);
    let copied = dir.0.join("projeto.v2 (2)");
    assert!(copied.join("vazia").is_dir());
    assert_eq!(fs::read(copied.join("interno.txt")).unwrap(), b"teste");
    assert!(folder.join("interno.txt").is_file());
    assert_eq!(fs::read(dir.0.join("LEIAME (2)")).unwrap(), b"LEIAME");
    assert_eq!(fs::read(dir.0.join("foto (2).png")).unwrap(), b"foto.png");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 6);
}

#[test]
fn duplicar_busca_recursiva_mantem_cada_copia_junto_da_origem_e_um_so_desfazer() {
    let dir = Folder::new("duplicar-busca");
    let folders = [dir.folder("a"), dir.folder("b")];
    for (i, folder) in folders.iter().enumerate() {
        fs::write(folder.join("igual.txt"), [i as u8]).unwrap();
    }
    let mut rt = open(&dir.0, (1000.0, 720.0), false);
    rt.update(|s, _| {
        s.ctrl.set_search_subfolders(true);
        s.ctrl.set_search_text("igual".into());
    });
    settle(&mut rt);
    command(&mut rt, 'a');
    assert_eq!(rt.state.selected.len(), 2);
    press(&mut rt, Key::Function(10), SHIFT);
    duplicate(&mut rt);
    for (i, folder) in folders.iter().enumerate() {
        assert_eq!(fs::read(folder.join("igual (2).txt")).unwrap(), [i as u8]);
        assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
    }
    assert_eq!(rt.state.ctrl.state.operations.len(), 1);
    command(&mut rt, 'z');
    rest(&mut rt);
    rt.click("confirm");
    settle(&mut rt);
    for (i, folder) in folders.iter().enumerate() {
        assert_eq!(fs::read(folder.join("igual.txt")).unwrap(), [i as u8]);
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    }
}

#[test]
fn aviso_de_erro_nao_bloqueia_a_confirmacao_e_volta_ao_fechar() {
    let dir = Folder::new("aviso-ativo");
    let source = dir.file("original.txt");
    let mut rt = open(&dir.0, (800.0, 600.0), false);
    let visible = |rt: &Runtime<GtApp>| rt.elements().iter().any(|e| e.role == "alert");
    rt.update(|s, _| s.toast("Erro de operação anterior", ToastKind::Error));
    rest(&mut rt);
    assert!(visible(&rt));
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Delete, Mods::NONE);
    rest(&mut rt);
    assert!(rt.state.modal.is_some());
    assert!(!visible(&rt));
    press(&mut rt, Key::Escape, Mods::NONE);
    rest(&mut rt);
    assert!(rt.state.modal.is_none());
    assert!(visible(&rt));
    assert!(source.exists());
}

#[test]
fn duplicar_no_botao_direito_age_na_selecao_inteira() {
    let dir = Folder::new("duplicar-mouse");
    dir.file("um.txt");
    dir.file("dois.txt");
    let mut rt = open(&dir.0, (640.0, 480.0), true);
    command(&mut rt, 'a');
    let (x, y) = handle_of(&rt, "um.txt");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    duplicate(&mut rt);
    assert!(dir.0.join("um (2).txt").is_file());
    assert!(dir.0.join("dois (2).txt").is_file());
}

#[test]
fn desfazer_duplicacao_preserva_todo_o_lote_se_o_conteudo_mudou() {
    let dir = Folder::new("desfazer-copia-modificada");
    let original = dir.folder("Projeto");
    let sub = original.join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("nota.txt"), "antes").unwrap();
    fs::write(original.join("outra.txt"), "outra").unwrap();
    let mut rt = open(&dir.0, (1200., 750.), true);
    rt.update(|s, _| s.duplicate(vec![original.clone()]));
    settle(&mut rt);
    let copy = dir.0.join("Projeto (2)");
    let note = copy.join("sub/nota.txt");
    assert_eq!(fs::read_to_string(&note).unwrap(), "antes");
    command(&mut rt, 'z');
    rest(&mut rt);
    rt.click("dismiss");
    rest(&mut rt);
    // O ctime no Linux pode ter uma resolução de um tick.
    std::thread::sleep(Duration::from_millis(25));
    let modified = fs::metadata(&note).unwrap().modified().unwrap();
    fs::write(&note, "depos").unwrap();
    fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    command(&mut rt, 'z');
    rest(&mut rt);
    rt.click("confirm");
    settle(&mut rt);
    assert_eq!(fs::read_to_string(&note).unwrap(), "depos");
    assert_eq!(fs::read_to_string(copy.join("outra.txt")).unwrap(), "outra");
    assert_eq!(fs::read_to_string(sub.join("nota.txt")).unwrap(), "antes");
    assert!(
        rt.state
            .ctrl
            .state
            .operations
            .iter()
            .any(|op| op.error_count > 0)
    );
}
