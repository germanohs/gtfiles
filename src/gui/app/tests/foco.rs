//! Para onde vai o teclado: depois de menus, botões e campos ele volta a agir na lista.
use std::sync::Arc;

use super::*;
use crate::app::state::TransferConflict;
use crate::gui::modals::Modal;
use crate::gui::network_dialog::NetworkForm;

const ALT: Mods = Mods {
    alt: true,
    ..Mods::NONE
};

fn here(rt: &Runtime<GtApp>) -> PathBuf {
    rt.state.ctrl.state.active_tab().current_path.clone()
}

/// Uma pasta com duas subpastas e a janela aberta nela.
fn two_folders(name: &str, size: (f32, f32)) -> (Folder, Runtime<GtApp>) {
    let dir = Folder::new(name);
    dir.folder("a");
    dir.folder("b");
    let rt = open(&dir.0, size, true);
    (dir, rt)
}

/// A seta anda na lista e o Enter abre a pasta em que ela parou.
fn assert_enter_opens(rt: &mut Runtime<GtApp>, target: &Path, after: &str) {
    press(rt, Key::Down, Mods::NONE);
    press(rt, Key::Enter, Mods::NONE);
    settle(rt);
    assert_eq!(here(rt), target, "Enter depois de {after}");
}

#[test]
fn fechar_o_menu_devolve_o_teclado_a_lista() {
    for name in ["Esc", "um clique fora", "escolher um item"] {
        let (dir, mut rt) = two_folders("menu-foco", (1000.0, 800.0));
        let (x, y) = handle_of(&rt, "a");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(&mut rt);
        assert!(rt.state.menu.is_some());
        match name {
            "Esc" => press(&mut rt, Key::Escape, Mods::NONE),
            "um clique fora" => {
                rt.pointer_down(990.0, 300.0);
                rt.pointer_up(990.0, 300.0);
            }
            // O último item do menu: alternar o favorito não mexe na lista.
            _ => rt.click_by_role("menuitem", "Favoritar pasta"),
        }
        settle(&mut rt);
        rest(&mut rt);
        assert!(rt.state.menu.is_none(), "{name} fecha o menu");
        assert_enter_opens(&mut rt, &dir.0.join("b"), name);
    }
}

#[test]
fn o_menu_aberto_pelo_teclado_devolve_o_foco_a_quem_o_abriu() {
    let (_dir, mut rt) = two_folders("menu-lateral", (1200.0, 800.0));
    let owner = |rt: &Runtime<GtApp>| {
        let focused = rt.elements().into_iter().find(|e| e.focused);
        focused.map(|e| e.path)
    };
    let rows = rt.elements();
    let mut rows = rows.into_iter().filter(|e| e.path.contains("/tree/"));
    let key = rows.find(|e| e.focusable).unwrap().key.unwrap();
    rt.update(move |_, tx| tx.focus(&key, true));
    settle(&mut rt);
    let before = owner(&rt);
    assert!(before.as_ref().is_some_and(|path| path.contains("/tree/")));
    press(&mut rt, Key::ContextMenu, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.menu.is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    rest(&mut rt);
    assert_eq!(owner(&rt), before);
}

#[test]
fn clicar_num_botao_nao_prende_o_enter() {
    for key in ["refresh", "details-toggle", "tab0", "operations-toggle"] {
        let (dir, mut rt) = two_folders("botao-foco", (1000.0, 700.0));
        rt.click(key);
        settle(&mut rt);
        assert_enter_opens(&mut rt, &dir.0.join("a"), key);
    }
    for key in ["nav-toggle", t!("Explorador", "Explorer")] {
        let (dir, mut rt) = two_folders("nav-foco", (1200.0, 700.0));
        rt.click(key);
        settle(&mut rt);
        assert_enter_opens(&mut rt, &dir.0.join("a"), key);
    }
    // "Voltar" repetido pelo Enter voltaria mais uma pasta.
    let (dir, mut rt) = two_folders("botao-voltar", (1000.0, 700.0));
    for _ in 0..2 {
        rt.update(|s, _| assert!(s.navigate(dir.0.join("a"))));
        settle(&mut rt);
        rt.update(|s, _| assert!(s.navigate(dir.0.clone())));
        settle(&mut rt);
    }
    rt.click("back");
    settle(&mut rt);
    rt.click("back");
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0);
    // A pasta de onde se veio fica escolhida.
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0.join("a"), "Enter depois de Voltar");
}

#[test]
fn atalhos_valem_com_a_lista_ainda_vazia() {
    let (dir, mut rt) = two_folders("carregando", (1000.0, 700.0));
    rt.update(|s, _| assert!(s.navigate(dir.0.join("a"))));
    settle(&mut rt);
    let wait = |s: &mut GtApp| {
        s.ctrl.state.is_loading = true;
        s.ctrl.state.all_items = Arc::default();
        s.ctrl.state.visible = Arc::default();
    };
    rt.update(move |s, _| wait(s));
    press(&mut rt, Key::Left, ALT);
    assert_eq!(here(&rt), dir.0, "Alt+← volta");
    settle(&mut rt);
    rt.update(move |s, _| wait(s));
    command(&mut rt, 'l');
    assert!(rt.state.address.is_some(), "Ctrl+L edita o endereço");
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.update(move |s, _| {
        wait(s);
        s.ctrl.state.is_searching = true;
    });
    press(&mut rt, Key::Escape, Mods::NONE);
    assert!(!rt.state.ctrl.state.is_searching, "Esc para a pesquisa");
}

#[test]
fn a_tecla_menu_abre_o_menu_do_item_escolhido() {
    let dir = Folder::new("tecla-menu");
    for i in 0..60 {
        dir.file(&format!("{i:02}.txt"));
    }
    for (key, mods) in [(Key::ContextMenu, Mods::NONE), (Key::Function(10), SHIFT)] {
        let mut rt = open(&dir.0, (1000.0, 800.0), true);
        rt.click(&format!("{}/name/handle", row_of(&rt, "02.txt")));
        settle(&mut rt);
        press(&mut rt, key, mods);
        assert_eq!(chosen(&rt), ["02.txt"], "a seleção não muda");
        assert!(rt.state.menu.is_some(), "o menu abre");
        let menu = rt.elements().into_iter().find(|e| e.role == "menu");
        let (top, row) = (menu.unwrap().rect[1], handle_of(&rt, "02.txt").1);
        assert!((top - row).abs() < 40.0, "{top} junto da linha {row}");
    }
}

#[test]
fn o_nome_em_edicao_que_sai_da_tela_e_cancelado() {
    let dir = Folder::new("renomear-fora");
    for i in 0..200 {
        dir.file(&format!("{i:03}.txt"));
    }
    let mut rt = open(&dir.0, (1000.0, 700.0), true);
    // F2 num item fora da tela rola até ele e continua aberto.
    press(&mut rt, Key::End, Mods::NONE);
    settle(&mut rt);
    rt.wheel(500.0, 400.0, 100_000.0);
    rest(&mut rt);
    press(&mut rt, Key::Function(2), Mods::NONE);
    rest(&mut rt);
    assert!(rt.state.rename.is_some(), "F2 rola até o item");
    assert!(rt.state.list.offset > 1000.0);
    rt.wheel(500.0, 400.0, 100_000.0);
    rest(&mut rt);
    assert!(rt.state.rename.is_none(), "fora da tela o nome é cancelado");
    press(&mut rt, Key::Home, Mods::NONE);
    assert_eq!(chosen(&rt), ["000.txt"], "as teclas voltam a valer");
}

#[test]
fn enter_na_busca_leva_o_teclado_aos_resultados() {
    let (_dir, mut rt) = two_folders("busca-foco", (1000.0, 700.0));
    command(&mut rt, 'f');
    settle(&mut rt);
    type_text(&mut rt, "b");
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    press(&mut rt, Key::Down, Mods::NONE);
    assert_eq!(chosen(&rt), ["b"]);
}

#[test]
fn alt_seta_navega_com_o_cursor_na_busca() {
    let (dir, mut rt) = two_folders("busca-alt", (1000.0, 700.0));
    rt.update(|s, _| assert!(s.navigate(dir.0.join("a"))));
    settle(&mut rt);
    for (key, expected) in [(Key::Left, dir.0.clone()), (Key::Right, dir.0.join("a"))] {
        command(&mut rt, 'f');
        settle(&mut rt);
        press(&mut rt, key, ALT);
        settle(&mut rt);
        assert_eq!(here(&rt), expected);
    }
}

#[test]
fn shift_com_delete_f2_e_enter_age_como_sem_shift() {
    let (dir, mut rt) = two_folders("shift", (1000.0, 700.0));
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Function(2), SHIFT);
    assert!(rt.state.rename.is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    // No Windows, Shift+Delete recorta.
    if cfg!(not(windows)) {
        press(&mut rt, Key::Delete, SHIFT);
        assert!(matches!(rt.state.modal, Some(Modal::ConfirmDelete { .. })));
        press(&mut rt, Key::Escape, Mods::NONE);
        settle(&mut rt);
    }
    press(&mut rt, Key::Enter, SHIFT);
    settle(&mut rt);
    assert_eq!(here(&rt), dir.0.join("a"));
}

#[test]
fn o_dialogo_de_rede_segura_os_atalhos() {
    let (_dir, mut rt) = two_folders("rede-atalhos", (1000.0, 800.0));
    command(&mut rt, 't');
    settle(&mut rt);
    rt.update(|s, _| {
        s.select_all();
        s.network = Some(NetworkForm::default());
    });
    settle(&mut rt);
    // Sem o cursor num campo, que ficaria com as teclas.
    rt.update(|_, tx| tx.blur());
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Delete, Mods::NONE);
    assert!(rt.state.modal.is_none(), "Delete não age atrás do diálogo");
    command(&mut rt, 'w');
    assert_eq!(rt.state.ctrl.state.tabs().len(), 2);
}

#[test]
fn enter_no_conflito_de_nomes_guarda_os_dois() {
    let (dir, other) = (Folder::new("conflito"), Folder::new("conflito-origem"));
    dir.file("nota.txt");
    let source = other.file("nota.txt");
    let mut rt = open(&dir.0, (1000.0, 700.0), true);
    let conflict = TransferConflict {
        paths: vec![source],
        target: dir.0.clone(),
        kind: Transfer::Copy,
        as_root: false,
        conflicts: vec!["nota.txt".into()],
    };
    rt.update(|s, _| s.modal = Some(Modal::CopyConflict(conflict)));
    settle(&mut rt);
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn recarregar_duas_vezes_mantem_a_selecao() {
    let (_dir, mut rt) = two_folders("f5-duas", (1000.0, 700.0));
    press(&mut rt, Key::Down, Mods::NONE);
    rt.key(KeyEvent {
        key: Key::Function(5),
        mods: Mods::NONE,
    });
    rt.key(KeyEvent {
        key: Key::Function(5),
        mods: Mods::NONE,
    });
    settle(&mut rt);
    assert_eq!(chosen(&rt), ["a"]);
}

#[test]
fn o_menu_do_painel_devolve_o_foco_a_linha_dele() {
    let (_dir, mut rt) = two_folders("menu-painel", (1000.0, 800.0));
    let mut shown = rt.elements().into_iter();
    let row = shown.find(|e| e.focusable && e.path.contains("/tree/"));
    let key = row.and_then(|e| e.key).expect("uma pasta na árvore");
    rt.update(|_, tx| tx.focus(key.clone(), true));
    settle(&mut rt);
    press(&mut rt, Key::ContextMenu, Mods::NONE);
    assert!(rt.state.menu.is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    settle(&mut rt);
    let focused = rt.elements().into_iter().find(|e| e.focused);
    assert_eq!(focused.and_then(|e| e.key), Some(key));
}
