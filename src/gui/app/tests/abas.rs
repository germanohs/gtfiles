//! Reorganizar abas não deve recarregar a pasta nem perder a seleção.
use super::*;

const MOVE: Mods = Mods {
    shift: true,
    ..CTRL
};

fn three(name: &str) -> (Folder, Runtime<GtApp>) {
    let dir = Folder::new(name);
    let a = dir.folder("a");
    let b = dir.folder("b");
    dir.file("item.txt");
    let mut rt = open(&dir.0, (1120.0, 640.0), true);
    rt.update(|s, _| {
        let st = &mut s.ctrl.state;
        st.open_new_tab(a);
        st.open_new_tab(b);
        st.switch_tab(0);
        st.active_tab_mut().back_stack.push(dir.0.join("a"));
    });
    rest(&mut rt);
    (dir, rt)
}

fn ids(rt: &Runtime<GtApp>) -> Vec<u64> {
    rt.state.ctrl.state.tabs().iter().map(|t| t.id).collect()
}

#[test]
fn botoes_e_teclado_movem_sem_recarregar_e_a_ordem_e_restaurada() {
    let (dir, mut rt) = three("abas-mover");
    let [a, b, c] = ids(&rt)[..] else { panic!() };
    rt.click(&row_of(&rt, "item.txt"));
    let version = rt.state.ctrl.state.load_version;
    press(&mut rt, Key::PageUp, MOVE);
    assert_eq!(ids(&rt), [a, b, c]);
    rt.click("move-tab-right");
    assert_eq!(ids(&rt), [b, a, c]);
    press(&mut rt, Key::PageDown, MOVE);
    press(&mut rt, Key::PageDown, MOVE);
    assert_eq!(ids(&rt), [b, c, a]);
    rt.click("move-tab-left");
    press(&mut rt, Key::PageUp, MOVE);
    assert_eq!(ids(&rt), [a, b, c]);
    press(&mut rt, Key::PageDown, MOVE);
    let st = &rt.state.ctrl.state;
    assert_eq!(st.active_tab_index(), 1);
    assert_eq!(st.active_tab().id, a);
    assert_eq!(st.active_tab().back_stack, [dir.0.join("a")]);
    assert_eq!(st.load_version, version);
    assert_eq!(rt.state.selected_paths(), [dir.0.join("item.txt")]);
    rt.update(|s, _| s.remember_session());
    let reopened = open_with(rt.state.ctrl.state.settings.clone(), (900.0, 600.0), true);
    let st = &reopened.state.ctrl.state;
    assert_eq!(st.active_tab_index(), 1);
    assert_eq!(st.active_tab().current_path, dir.0);
    assert_eq!(st.tabs()[0].current_path, dir.0.join("a"));
}

#[test]
fn arrastar_outra_aba_preserva_a_ativa_e_clique_ainda_troca() {
    let (dir, mut rt) = three("abas-arraste");
    let [a, b, c] = ids(&rt)[..] else { panic!() };
    let left = rt.find("tab0").unwrap();
    let right = rt.find("tab2").unwrap();
    drag(&mut rt, right, left);
    assert_eq!(rt.state.tab_drag, Some((2, 0)));
    rt.pointer_up(left.0, left.1);
    rest(&mut rt);
    assert_eq!(ids(&rt), [c, a, b]);
    assert_eq!(rt.state.ctrl.state.active_tab().id, a);
    assert_eq!(rt.state.tab_drag, None);
    rt.click("tab0");
    settle(&mut rt);
    assert_eq!(
        rt.state.ctrl.state.active_tab().current_path,
        dir.0.join("b")
    );
    drag(&mut rt, left, right);
    rt.pointer_up(right.0, right.1);
    rest(&mut rt);
    assert_eq!(ids(&rt), [a, b, c]);
    assert_eq!(rt.state.ctrl.state.active_tab().id, c);
    rt.click("tab2/close");
    settle(&mut rt);
    assert_eq!(ids(&rt), [a, b]);
}

#[test]
fn cancelar_arraste_nao_altera_a_ordem() {
    let (_dir, mut rt) = three("abas-cancelar");
    let before = ids(&rt);
    let left = rt.find("tab0").unwrap();
    let right = rt.find("tab2").unwrap();
    drag(&mut rt, left, right);
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.pointer_up(right.0, right.1);
    rest(&mut rt);
    assert_eq!(rt.state.tab_drag, None);
    assert_eq!(ids(&rt), before);
    drag(&mut rt, left, right);
    rt.pointer_up(right.0, right.1 + 80.0);
    rest(&mut rt);
    assert_eq!(ids(&rt), before);
}

#[test]
fn abas_da_mesma_pasta_cruzam_a_faixa_visivel_sem_trocar_de_identidade() {
    use kit_rune::rune::PointerButton;
    let dir = Folder::new("abas-iguais");
    let mut rt = open(&dir.0, (480.0, 480.0), false);
    assert!(rt.find("move-tab-left").is_none());
    rt.update(|s, _| {
        for _ in 1..8 {
            s.ctrl.state.open_new_tab(dir.0.clone());
        }
    });
    rest(&mut rt);
    let active = rt.state.ctrl.state.active_tab().id;
    for i in (0..7).rev() {
        rt.click("move-tab-left");
        rest(&mut rt);
        assert_eq!(rt.state.ctrl.state.active_tab_index(), i);
        assert_eq!(rt.state.ctrl.state.active_tab().id, active);
        assert!(rt.find(&format!("tab{i}")).is_some());
    }
    press(&mut rt, Key::Tab, CTRL);
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.active_tab_index(), 1);
    let (x, y) = rt.find("tab0").unwrap();
    rt.button_down(x, y, PointerButton::Middle);
    rt.button_up(x, y, PointerButton::Middle);
    settle(&mut rt);
    assert!(!ids(&rt).contains(&active));
    assert_eq!(ids(&rt).len(), 7);
}
