//! Colunas da lista: ordem, largura e o sentido da primeira ordenação.
use kit_rune::rune::ElementInfo;

use super::*;
use crate::core::models::SortColumn;
use crate::core::search_query::SearchRequest;

/// Os títulos do cabeçalho, da esquerda para a direita, com o começo e a largura de cada um.
fn header(rt: &Runtime<GtApp>) -> Vec<(String, f32, f32)> {
    let mut cells: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| {
            let (parent, id) = e.path.rsplit_once('/')?;
            let title = parent.ends_with("/header") && id != "rule";
            title.then(|| (id.to_string(), e.rect[0], e.rect[2]))
        })
        .collect();
    cells.sort_by(|a, b| a.1.total_cmp(&b.1));
    cells
}

fn order(rt: &Runtime<GtApp>) -> Vec<String> {
    header(rt).into_iter().map(|cell| cell.0).collect()
}

fn width(rt: &Runtime<GtApp>, id: &str) -> f32 {
    header(rt).iter().find(|cell| cell.0 == id).unwrap().2
}

fn names(rt: &Runtime<GtApp>) -> Vec<String> {
    let st = &rt.state.ctrl.state;
    let name = |&i: &usize| st.all_items[i].name.clone();
    st.visible.iter().map(name).collect()
}

fn click(rt: &mut Runtime<GtApp>, id: &str) {
    let (x, y) = rt.find(&format!("header/{id}")).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn drop_at(rt: &mut Runtime<GtApp>, from: (f32, f32), to: (f32, f32)) {
    drag(rt, from, to);
    rt.pointer_up(to.0, to.1);
    settle(rt);
}

/// As mesmas preferências de `open`, para mudar alguma.
fn settings_for(dir: &Folder) -> ExplorerSettings {
    ExplorerSettings {
        last_tabs: vec![dir.0.to_string_lossy().into_owned()],
        ..Default::default()
    }
}

/// A janela com o resultado de `*.txt` na página Pesquisa ou, sem `search`, no Explorador.
fn list(dir: &Folder, settings: ExplorerSettings, width: f32, search: bool) -> Runtime<GtApp> {
    if !dir.0.join("a.txt").exists() {
        dir.file("a.txt");
        dir.file("b.txt");
    }
    let mut rt = open_with(settings, (width, 800.0), true);
    if search {
        rt.update(|s, _| {
            s.page = Page::Search;
            let request = SearchRequest {
                name_query: "*.txt".into(),
                search_subfolders: true,
                ..Default::default()
            };
            s.ctrl.start_advanced_search(request).unwrap();
        });
        steady(&mut rt);
    }
    rt
}

fn steady(rt: &mut Runtime<GtApp>) {
    settle(rt);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
}

/// Puxa a divisória à direita de `id` em `steps` passos e devolve onde ela esteve em cada um.
fn pull(rt: &mut Runtime<GtApp>, id: &str, dx: f32, steps: u8) -> Vec<f32> {
    let edge = format!("header/{id}/resize");
    let (x, y) = rt.find(&edge).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    let mut trail = Vec::new();
    for step in 1..=steps {
        let to = dx * f32::from(step) / f32::from(steps);
        rt.pointer_move(x + to, y);
        rt.frame(1.0 / 60.0);
        trail.push(rt.find(&edge).unwrap().0 - x - to);
    }
    rt.pointer_up(x + dx, y);
    steady(rt);
    trail
}

fn focus(rt: &Runtime<GtApp>) -> String {
    let focused = rt.elements().into_iter().find(|e| e.focused);
    focused.map(|e| e.path).unwrap_or_default()
}

#[test]
fn o_primeiro_clique_traz_o_maior_o_mais_recente_ou_a_letra_a() {
    let dir = Folder::new("colunas-ordem");
    for (name, size, age) in [("b.txt", 30, 200), ("a.txt", 10, 300), ("c.txt", 20, 100)] {
        let path = dir.file(name);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_len(size).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    let mut rt = open(&dir.0, (1200.0, 700.0), true);
    assert_eq!(names(&rt), ["a.txt", "b.txt", "c.txt"]);
    click(&mut rt, "size");
    assert_eq!(names(&rt), ["b.txt", "c.txt", "a.txt"], "maiores primeiro");
    click(&mut rt, "size");
    assert_eq!(
        names(&rt),
        ["a.txt", "c.txt", "b.txt"],
        "clicar de novo inverte"
    );
    click(&mut rt, "modified");
    assert_eq!(names(&rt), ["c.txt", "b.txt", "a.txt"], "recentes primeiro");
    click(&mut rt, "name");
    assert_eq!(names(&rt), ["a.txt", "b.txt", "c.txt"], "ordem alfabética");
}

#[test]
fn arrastar_o_titulo_muda_a_coluna_de_lugar() {
    let dir = Folder::new("colunas-lugar");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1500.0, 700.0), true);
    assert_eq!(order(&rt), ["name", "modified", "kind", "size"]);
    let from = rt.find("header/size").unwrap();
    let to = rt.find("header/name").unwrap();
    drop_at(&mut rt, from, (to.0 - 200.0, to.1));
    assert_eq!(order(&rt), ["size", "name", "modified", "kind"]);
    // As linhas seguem o cabeçalho, e a coluna que não aparece agora continua no lugar dela.
    let spoken = format!("{:?}", rt.accessibility_tree());
    assert!(spoken.contains("\"a.txt 5 B "), "a linha não seguiu");
    let saved = &rt.state.ctrl.state.settings.column_order;
    assert_eq!(saved, &["size", "name", "location", "modified", "kind"]);
}

#[test]
fn arrastar_a_divisoria_muda_a_largura_e_o_nome_fica_com_a_sobra() {
    let dir = Folder::new("colunas-largura");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1500.0, 700.0), true);
    let (name, modified) = (width(&rt, "name"), width(&rt, "modified"));
    let edge = rt.find("header/name/resize").unwrap();
    drop_at(&mut rt, edge, (edge.0 - 80.0, edge.1));
    assert!((width(&rt, "modified") - modified - 80.0).abs() < 1.5);
    assert!((width(&rt, "name") - name + 80.0).abs() < 1.5);
    let saved = rt.state.ctrl.state.settings.column_widths.clone();
    assert_eq!(saved.keys().collect::<Vec<_>>(), ["modified"]);

    // Com a janela maior, só o nome cresce.
    let before = width(&rt, "name");
    rt.set_viewport((1600.0, 700.0), 1.0);
    settle(&mut rt);
    assert!((width(&rt, "name") - before - 100.0).abs() < 1.5);

    // Dois cliques na divisória voltam ao padrão.
    let edge = rt.find("header/name/resize").unwrap();
    rt.pointer_move(edge.0, edge.1);
    for _ in 0..2 {
        rt.pointer_down(edge.0, edge.1);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(edge.0, edge.1);
        rt.frame(1.0 / 60.0);
    }
    rt.settle_all();
    settle(&mut rt);
    assert_eq!(width(&rt, "modified"), modified);
    assert!(rt.state.ctrl.state.settings.column_widths.is_empty());
}

#[test]
fn as_colunas_salvas_voltam_e_um_valor_estragado_nao_atrapalha() {
    let dir = Folder::new("colunas-salvas");
    dir.file("a.txt");
    let mut settings = ExplorerSettings {
        last_tabs: vec![dir.0.to_string_lossy().into_owned()],
        column_order: ["kind", "nada", "kind", "name"].map(String::from).into(),
        ..Default::default()
    };
    settings.column_widths.insert("kind".into(), 200);
    settings.column_widths.insert("size".into(), u32::MAX);
    let mut rt = open_with(settings, (1500.0, 700.0), true);
    assert_eq!(order(&rt)[..2], ["kind", "name"]);
    assert_eq!(width(&rt, "kind"), 200.0);
    assert!(width(&rt, "name") >= 120.0);
    click(&mut rt, "kind");
}

#[test]
fn o_menu_do_titulo_move_a_coluna_sem_arrastar() {
    let dir = Folder::new("colunas-menu");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1500.0, 700.0), true);
    let start = width(&rt, "modified");
    choose(&mut rt, "modified", "Alargar");
    assert_eq!(width(&rt, "modified"), start + 24.0);
    choose(&mut rt, "modified", "Estreitar");
    assert_eq!(width(&rt, "modified"), start);
    choose(&mut rt, "modified", "Mover para a esquerda");
    assert_eq!(order(&rt), ["modified", "name", "kind", "size"]);
    // A primeira coluna não tem para onde ir.
    choose(&mut rt, "modified", "Mover para a esquerda");
    assert_eq!(order(&rt), ["modified", "name", "kind", "size"]);
}

#[test]
fn a_divisoria_vai_ate_o_ponteiro_mesmo_quando_outra_coluna_passa_a_caber() {
    let dir = Folder::new("colunas-entra");
    for (window, id) in [
        (700.0, "location"),
        (760.0, "location"),
        (1100.0, "location"),
        (1200.0, "location"),
        (1300.0, "modified"),
    ] {
        let mut rt = list(&dir, settings_for(&dir), window, true);
        let before = width(&rt, id);
        let trail = pull(&mut rt, id, -60.0, 30);
        assert!(
            trail.iter().all(|off| off.abs() < 1.5),
            "{window}: {trail:?}"
        );
        let change = width(&rt, id) - before;
        assert!((change + 60.0).abs() < 2.0, "{window} px, {id}: {change}");
    }
}

#[test]
fn a_borda_da_ultima_coluna_guarda_a_largura_que_se_ve() {
    let dir = Folder::new("colunas-borda");
    for search in [false, true] {
        for steps in [5, 6, 9, 10] {
            let mut rt = list(&dir, settings_for(&dir), 1200.0, search);
            pull(&mut rt, "size", 450.0, steps);
            let seen = width(&rt, "size");
            let saved = rt.state.ctrl.state.settings.column_widths["size"] as f32;
            assert!((saved - seen).abs() < 1.5, "{search}: {saved} e {seen}");
            assert!(seen > 96.0, "{search}: não cresceu");
        }
    }
}

#[test]
fn a_ultima_coluna_no_limite_nao_passa_da_lista() {
    let dir = Folder::new("coluna-limite");
    let mut rt = list(&dir, settings_for(&dir), 1600.0, false);
    pull(&mut rt, "size", 700.0, 6);
    let (_, x, wide) = header(&rt).pop().unwrap();
    let elements = rt.elements();
    let list = elements.iter().find(|e| e.path.ends_with("/list")).unwrap();
    let left = list.rect[0] + list.rect[2] - 8.0 - x - wide;
    assert!((-0.6..2.6).contains(&left), "sobrou {left}");
}

#[test]
fn com_uma_coluna_encolhida_so_mexem_as_da_divisoria() {
    let dir = Folder::new("colunas-encolhida");
    let mut settings = settings_for(&dir);
    settings.column_widths.insert("location".into(), 539);
    let mut rt = list(&dir, settings, 1200.0, true);
    let before = header(&rt);
    let location = width(&rt, "location");
    assert!(location < 500.0, "devia estar encolhida: {location}");
    let trail = pull(&mut rt, "modified", 30.0, 10);
    assert!(trail.iter().all(|off| off.abs() < 1.5), "{trail:?}");
    for (id, change) in [("location", 0.0), ("modified", 30.0), ("size", -30.0)] {
        let old = before.iter().find(|cell| cell.0 == id).unwrap().2;
        let new = width(&rt, id);
        assert!((new - old - change).abs() < 2.0, "{id}: {old} e {new}");
    }
    assert_eq!(
        rt.state.ctrl.state.settings.column_widths["location"], 539,
        "Local não foi editada"
    );
    let saved = rt.state.ctrl.state.settings.clone();
    let rt = list(&dir, saved, 2100.0, true);
    assert!((width(&rt, "location") - 539.0).abs() < 1.5);
}

#[test]
fn a_borda_do_nome_por_ultimo_nao_mexe_em_nada() {
    let dir = Folder::new("colunas-nome-fim");
    let mut settings = settings_for(&dir);
    settings.column_order = ["location", "modified", "kind", "size", "name"]
        .map(String::from)
        .into();
    for search in [false, true] {
        for dx in [-120.0, 120.0] {
            let mut rt = list(&dir, settings.clone(), 1300.0, search);
            let before = header(&rt);
            let edge = rt.find("header/name/resize").unwrap();
            rt.pointer_move(edge.0, edge.1);
            rt.pointer_down(edge.0, edge.1);
            for step in 1..=4 {
                rt.pointer_move(edge.0 + dx * step as f32 / 4.0, edge.1);
                rt.frame(1.0 / 60.0);
                assert_eq!(header(&rt), before, "{search}, {dx}, passo {step}");
            }
            rt.pointer_up(edge.0 + dx, edge.1);
            steady(&mut rt);
            assert_eq!(header(&rt), before, "{search}, {dx}");
            // A divisória à esquerda do nome continua mudando a largura.
            let size = width(&rt, "size");
            pull(&mut rt, "size", 40.0, 5);
            assert!((width(&rt, "size") - size - 40.0).abs() < 1.5);
        }
    }
}

#[test]
fn as_setas_seguem_depois_de_mexer_no_cabecalho() {
    let dir = Folder::new("colunas-setas");
    let mut rt = list(&dir, settings_for(&dir), 1300.0, true);
    let (x, y) = rt.find("r0").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    steady(&mut rt);
    let down = |rt: &mut Runtime<GtApp>, after: &str| {
        press(rt, Key::Up, Mods::NONE);
        press(rt, Key::Up, Mods::NONE);
        let first = focus(rt);
        assert!(first.ends_with("/results-list"), "{after}: {first}");
    };
    click(&mut rt, "size");
    down(&mut rt, "ordenar");
    pull(&mut rt, "modified", 20.0, 4);
    down(&mut rt, "largura");
    let from = rt.find("header/size").unwrap();
    let to = rt.find("header/modified").unwrap();
    drop_at(&mut rt, from, to);
    down(&mut rt, "ordem");
}

#[test]
fn os_titulos_se_usam_pelo_teclado() {
    let dir = Folder::new("colunas-teclado");
    for search in [false, true] {
        let mut rt = list(&dir, settings_for(&dir), 1300.0, search);
        let header = |rt: &Runtime<GtApp>| focus(rt).ends_with("/columns");
        for _ in 0..60 {
            press(&mut rt, Key::Tab, Mods::NONE);
            if header(&rt) {
                break;
            }
        }
        assert!(header(&rt), "{search}: o Tab não chegou aos títulos");
        for _ in 0..4 {
            press(&mut rt, Key::Right, Mods::NONE);
        }
        press(&mut rt, Key::Enter, Mods::NONE);
        steady(&mut rt);
        let state = &rt.state.ctrl.state;
        let order = if search {
            state.result_order
        } else {
            (
                state.active_tab().sort_column,
                state.active_tab().sort_ascending,
            )
        };
        assert_eq!(order, (SortColumn::Size, false), "{search}");
        assert!(header(&rt), "{search}: {}", focus(&rt));
        // A tecla Menu abre as ações da coluna, e o foco volta para o título.
        press(&mut rt, Key::ContextMenu, Mods::NONE);
        steady(&mut rt);
        assert!(rt.state.menu.is_some(), "{search}");
        press(&mut rt, Key::Enter, Mods::NONE);
        steady(&mut rt);
        let saved = &rt.state.ctrl.state.settings.column_order;
        assert_eq!(saved.last().unwrap(), "kind", "{search}: não andou");
        assert!(header(&rt), "{search}: {}", focus(&rt));
    }
}

#[test]
fn ordenar_volta_ao_comeco_da_lista() {
    let dir = Folder::new("colunas-topo");
    for i in 0..200 {
        dir.file(&format!("a{i}.txt"));
    }
    dir.file("a.txt");
    for search in [false, true] {
        let mut rt = list(&dir, settings_for(&dir), 1200.0, search);
        let first = |rt: &Runtime<GtApp>| {
            let rows = rt.elements().into_iter().filter(|e| e.role == "option");
            let first = rows
                .filter(|e| !e.exiting)
                .min_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
            first.and_then(|e| e.accessible_name).unwrap()
        };
        let top = first(&rt);
        let list = if search { "results-list" } else { "list" };
        let (x, y) = rt.find(list).unwrap();
        rt.wheel_xy(x, y, 0.0, -2000.0);
        steady(&mut rt);
        assert_ne!(first(&rt), top, "{search}: a roda não andou");
        click(&mut rt, "size");
        click(&mut rt, "name");
        steady(&mut rt);
        assert!(first(&rt).starts_with("a.txt "), "{search}: {}", first(&rt));
    }
}

#[test]
fn o_local_parte_da_pasta_pesquisada_e_mostra_sempre_a_ultima() {
    let dir = Folder::new("colunas-local");
    let long = "um caminho comprido o bastante para não caber em coluna nenhuma";
    for year in ["2024", "2025"] {
        let place = dir.0.join(long).join(year);
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("nota.txt"), "x").unwrap();
    }
    let rt = list(&dir, settings_for(&dir), 1000.0, true);
    let all = rt.elements();
    let name = dir.0.file_name().unwrap().to_string_lossy();
    let mut shown = Vec::new();
    for cell in all.iter().filter(|e| e.path.ends_with("/#0/location")) {
        let inside = format!("{}/", cell.path);
        let parts = all.iter().filter(|e| e.path.starts_with(&inside));
        let parts: Vec<_> = parts.map(|e| (e.text.clone().unwrap(), e.rect)).collect();
        let whole: String = parts.iter().map(|part| part.0.as_str()).collect();
        assert!(whole.starts_with(name.as_ref()), "{whole}");
        let (last, rect) = parts.last().unwrap();
        let end = cell.rect[0] + cell.rect[2];
        assert!(rect[0] + rect[2] <= end + 0.5, "{last} cortado");
        shown.push(last.clone());
    }
    shown.sort();
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(shown[..2], [format!("{sep}2024"), format!("{sep}2025")]);
}

/// Abre o menu do título `id` e clica no item `label`.
fn choose(rt: &mut Runtime<GtApp>, id: &str, label: &str) {
    let (x, y) = rt.find(&format!("header/{id}")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.settle_all();
    settle(rt);
    let named = |e: &ElementInfo| e.accessible_name.as_deref() == Some(label) && !e.exiting;
    let item = rt.elements().into_iter().find(named).unwrap();
    let (x, y) = (
        item.rect[0] + item.rect[2] / 2.0,
        item.rect[1] + item.rect[3] / 2.0,
    );
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
    rt.update(|s, _| s.menu = None);
    rt.settle_all();
    settle(rt);
}

#[test]
fn ordenar_muitos_arquivos_mantem_a_selecao_atual_e_respeita_o_filtro_novo() {
    use crate::core::models::ExplorerItem;
    const N: usize = 25_001;
    let dir = Folder::new("colunas-grande");
    dir.file("base.txt");
    let mut rt = open(&dir.0, (1100.0, 700.0), true);
    let model = ExplorerItem::from_path(&dir.0.join("base.txt")).unwrap();
    rt.update(|s, _| {
        let st = &mut s.ctrl.state;
        st.settings.search_subfolders = false;
        st.all_items = (0..N)
            .map(|i| ExplorerItem {
                name: format!("{i:05}.txt"),
                full_path: dir.0.join(format!("{i:05}.txt")),
                size: i as u64,
                ..model.clone()
            })
            .collect::<Vec<_>>()
            .into();
        st.visible = (0..N).collect::<Vec<_>>().into();
        s.select_row(3, false, false);
        s.sort_by(SortColumn::Size);
        assert_eq!(
            s.ctrl.state.visible[0], 0,
            "a ordenação não pode bloquear o clique"
        );
        s.sort_by(SortColumn::Name);
        s.sort_by(SortColumn::Name);
        s.select_row(7, true, false);
    });
    let limit = Instant::now() + Duration::from_secs(10);
    while rt.state.ctrl.state.active_tab().sort_ascending {
        assert!(Instant::now() < limit);
        rt.frame(1.0 / 60.0);
    }
    let s = &rt.state;
    assert_eq!(s.ctrl.state.visible[0], N - 1);
    assert_eq!(s.anchor_row, Some(N - 4));
    assert_eq!(s.cursor_row, Some(N - 8));
    assert_eq!(
        s.selected.iter().copied().collect::<Vec<_>>(),
        [3, 4, 5, 6, 7]
    );
    rt.update(|s, _| {
        s.sort_by(SortColumn::Size);
        s.ctrl.set_search_text("00017.txt".to_owned());
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.ctrl.state.visible.as_slice(), &[17]);
    assert!(rt.state.list.sorting.is_none());
}

#[test]
fn aumentar_a_janela_nao_encolhe_uma_coluna_que_ja_cabia() {
    let dir = Folder::new("colunas-espaco");
    let mut prefs = settings_for(&dir);
    prefs.show_column_kind = false;
    prefs.column_widths.insert("size".into(), 480);
    prefs.column_widths.insert("modified".into(), 235);
    let rt = list(&dir, prefs, 1300.0, false);
    let mut last = 0.0;
    for width in 700..900 {
        let cols = rt.state.list_table(width as f32).visible_columns(&rt.state);
        let modified = cols
            .iter()
            .find(|c| c.id() == "modified")
            .unwrap()
            .fixed_width()
            .unwrap();
        assert!(
            modified >= last,
            "janela {width}, de {last} para {modified}"
        );
        last = modified;
    }
    assert_eq!(last, 235.0);
}

#[test]
fn busca_rapida_distingue_nomes_iguais_em_janela_estreita() {
    let dir = Folder::new("origem-na-busca");
    for place in ["site", "api"] {
        dir.folder(place);
        dir.file(&format!("{place}/main.rs"));
    }
    for (window, chosen) in [
        (480., None),
        (560., Some(700)),
        (800., None),
        (1080., Some(560)),
    ] {
        let mut prefs = settings_for(&dir);
        if let Some(w) = chosen {
            prefs.column_widths.insert("location".into(), w);
        }
        let mut rt = open_with(prefs, (window, 560.), true);
        assert!(rt.find("header/location").is_none());
        command(&mut rt, 'f');
        settle(&mut rt);
        type_text(&mut rt, "main.rs");
        press(&mut rt, Key::Enter, Mods::NONE);
        settle(&mut rt);
        rest(&mut rt);
        assert_eq!(names(&rt), ["main.rs", "main.rs"]);
        assert!(
            rt.find("header/location").is_some(),
            "faltou Local a {window} px"
        );
        assert!(width(&rt, "name") >= 119.);
        assert!(header(&rt).iter().all(|(_, x, w)| *x + *w <= window + 1.));
        let all = rt.elements();
        for end in ["site", "api"] {
            assert!(
                all.iter().any(|e| !e.exiting
                    && e.path.contains("/location/")
                    && e.text.as_deref().is_some_and(|t| t.ends_with(end))),
                "faltou {end}"
            );
        }
        rt.click("clear-search");
        settle(&mut rt);
        rest(&mut rt);
        assert!(rt.find("header/location").is_none());
        assert_eq!(
            rt.state
                .ctrl
                .state
                .settings
                .column_widths
                .get("location")
                .copied(),
            chosen
        );
    }
}
