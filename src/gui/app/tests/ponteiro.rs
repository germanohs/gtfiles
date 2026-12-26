//! Mouse na lista: abrir, retângulo de seleção, rolagem e arquivos trazidos de outro programa.
use super::*;
use kit_rune::rune::WheelEvent;

/// Uma pasta com `count` arquivos e a subpasta `sub`, também cheia.
fn full_folder(name: &str, count: usize) -> Folder {
    let dir = Folder::new(name);
    let sub = dir.folder("sub");
    for i in 0..count {
        dir.file(&format!("{i:03}.txt"));
        std::fs::write(sub.join(format!("{i:03}.txt")), "").unwrap();
    }
    dir
}

fn click_times(rt: &mut Runtime<GtApp>, at: (f32, f32), times: usize) {
    for _ in 0..times {
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        settle(rt);
    }
}

#[test]
fn a_pasta_aberta_comeca_no_topo() {
    let dir = full_folder("topo", 100);
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    press(&mut rt, Key::End, Mods::NONE);
    settle(&mut rt);
    assert!(rt.state.list.offset > 1000.0);
    rt.update(|s, _| assert!(s.navigate(dir.0.join("sub"))));
    settle(&mut rt);
    rest(&mut rt);
    assert_eq!(rt.state.list.offset, 0.0);
    assert!(rt.find(&row_of(&rt, "000.txt")).is_some());
}

#[test]
fn so_o_segundo_clique_abre() {
    let dir = Folder::new("cliques");
    let deep = dir.0.join("x/x/x");
    std::fs::create_dir_all(&deep).unwrap();
    for times in [2, 3, 4] {
        // No nome e fora dele: são dois caminhos até a mesma ação.
        for x in [None, Some(900.0)] {
            let mut rt = open(&dir.0, (1000.0, 600.0), true);
            let name = handle_of(&rt, "x");
            click_times(&mut rt, (x.unwrap_or(name.0), name.1), times);
            let here = &rt.state.ctrl.state.active_tab().current_path;
            assert_eq!(*here, dir.0.join("x"), "{times} cliques");
        }
    }
}

#[test]
fn ctrl_shift_soma_o_intervalo_e_shift_o_troca() {
    let dir = Folder::new("intervalo");
    for name in ["0", "1", "2", "3", "4"] {
        dir.file(name);
    }
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    rt.update(|s, _| {
        s.select_row(0, false, false);
        s.select_row(2, false, true);
        s.select_row(4, true, true);
    });
    assert_eq!(chosen(&rt), ["0", "2", "3", "4"]);
    rt.update(|s, _| s.select_row(3, true, false));
    assert_eq!(chosen(&rt), ["2", "3"]);
}

#[test]
fn soltar_durante_uma_recarga_desfaz_o_retangulo() {
    let dir = full_folder("retangulo-recarga", 100);
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let y = handle_of(&rt, "005.txt").1;
    drag(&mut rt, (950.0, y), (900.0, y - 100.0));
    assert!(rt.state.band.is_some());
    rt.update(|s, _| s.ctrl.state.is_loading = true);
    rt.pointer_up(900.0, y - 100.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.band.is_none());
}

#[test]
fn o_retangulo_na_borda_rola_a_lista() {
    let dir = full_folder("retangulo-borda", 100);
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    let y = handle_of(&rt, "002.txt").1;
    drag(&mut rt, (950.0, y), (900.0, 599.0));
    let shown = rt.state.selected.len();
    let limit = Instant::now() + Duration::from_secs(5);
    while rt.state.list.offset < 200.0 {
        assert!(Instant::now() < limit, "a lista ficou parada");
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(rt.state.selected.len() > shown + 3, "a seleção acompanha");
    rt.pointer_up(900.0, 599.0);
    rt.frame(1.0 / 60.0);
    let stopped = rt.state.list.offset;
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(rt.state.list.offset, stopped, "para ao soltar");
}

#[test]
fn a_previa_da_pasta_nao_aceita_clique() {
    let dir = Folder::new("previa");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    rt.update(|s, _| s.ctrl.state.is_loading = true);
    rt.frame(1.0 / 60.0);
    let (x, y) = handle_of(&rt, "a.txt");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    assert!(chosen(&rt).is_empty());
}

#[test]
fn arquivos_de_fora_dizem_onde_vao_cair() {
    let (dir, other) = (Folder::new("aviso-solta"), Folder::new("aviso-origem"));
    let source = other.file("nota.txt");
    let mut rt = open(&dir.0, (1000.0, 600.0), true);
    for page in [Page::Explorer, Page::Operations] {
        rt.update(move |s, _| s.page = page);
        rest(&mut rt);
        assert!(rt.find("drop-hint").is_none());
        rt.drag_files(vec![source.clone()], Some((600.0, 400.0)));
        settle(&mut rt);
        assert!(rt.find("drop-hint").is_some(), "o aviso aparece");
        rt.drag_files_leave();
        settle(&mut rt);
        assert!(rt.find("drop-hint").is_none(), "e some com o arrasto");
    }
    // Em outra página os arquivos também vão para a pasta atual.
    rt.drag_files(vec![source.clone()], Some((600.0, 400.0)));
    rt.drop_files(vec![source], Some((600.0, 400.0)));
    settle(&mut rt);
    assert!(dir.0.join("nota.txt").exists());
    assert!(rt.find("drop-hint").is_none(), "e some depois de soltar");
}

#[test]
fn roda_responde_logo_sem_saltar_nem_alterar_a_distancia() {
    let dir = full_folder("roda", 80);
    let size = (1100.0, 700.0);
    let mut rt = open(&dir.0, size, true);
    rt.set_viewport(size, 1.75);
    rt.set_system_reduced_motion(false);
    // Relógio simulado de 120 Hz, independente do tempo de execução do teste.
    let dt = 1.0 / 120.0;
    rt.frame(dt);
    rt.wheel_event(WheelEvent::new(0.0, -120.0).at(600.0, 380.0).notch(true));
    let mut last = 0.0;
    for frame in 1..=30 {
        rt.frame(dt);
        let y = rt.scroll_offset_f64("list-scroll").unwrap().1;
        assert!((0.0..=15.0).contains(&(y - last)), "{frame}: {last} → {y}");
        if frame == 2 {
            assert!(y >= 12.0, "início lento: {y}");
        }
        if frame == 8 {
            assert!(y >= 60.0, "não chegou à metade: {y}");
        }
        last = y;
    }
    assert!((last - 120.0).abs() < 0.01);
}

#[test]
fn roda_sem_animacoes_e_movimento_preciso_sao_imediatos() {
    let dir = full_folder("roda-direta", 80);
    let notch = WheelEvent::new(0.0, -120.0).notch(true);
    let precise = WheelEvent::new(0.0, -7.5).precise(true);
    for (reduced_motion, event, expected) in [(true, notch, 120.0), (false, precise, 7.5)] {
        let mut rt = open(&dir.0, (1100.0, 700.0), true);
        rt.set_system_reduced_motion(reduced_motion);
        rt.frame(1.0 / 120.0);
        rt.wheel_event(event.at(600.0, 380.0));
        rt.frame(1.0 / 120.0);
        let y = rt.scroll_offset_f64("list-scroll").unwrap().1;
        assert!((y - expected).abs() < 0.01, "{y} ≠ {expected}");
    }
}
