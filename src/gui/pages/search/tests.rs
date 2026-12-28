//! Testes da pesquisa avançada, sem abrir a janela.
use std::path::PathBuf;
use std::time::Instant;

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::*;
use crate::core::models::SortColumn;
use crate::gui::app::tests::{Folder, open, press, settle};
use crate::gui::pages;

/// Três arquivos com "total" e um sem.
fn sample(name: &str) -> Folder {
    let folder = Folder::new(name);
    std::fs::create_dir(folder.0.join("sub")).unwrap();
    std::fs::write(folder.0.join("a.txt"), "um\ntotal 1\ntotal 2\n").unwrap();
    std::fs::write(folder.0.join("b.rs"), "let total = 3;\n").unwrap();
    std::fs::write(folder.0.join("sub/c.txt"), "o total\n").unwrap();
    std::fs::write(folder.0.join("nada.txt"), "vazio\n").unwrap();
    folder
}

fn open_search(folder: &Folder, size: (f32, f32), dark: bool) -> Runtime<GtApp> {
    let mut rt = open(&folder.0, size, dark);
    rt.update(|s, _| s.page = pages::Page::Search);
    rt.settle_all();
    rt
}

fn write(rt: &mut Runtime<GtApp>, field: &str, words: &str) {
    rt.click(field);
    for c in words.chars() {
        press(rt, Key::Text(c.into()), Mods::NONE);
    }
}

fn enter(rt: &mut Runtime<GtApp>) {
    press(rt, Key::Enter, Mods::NONE);
    settle(rt);
    rt.settle_all();
}

#[test]
fn limpar_e_sair_da_pesquisa_liberam_as_previas() {
    let folder = sample("busca-liberar");
    for action in ["search-clear", "exit-search", t!("Explorador", "Explorer")] {
        let mut rt = open_search(&folder, (1200.0, 800.0), true);
        write(&mut rt, "search-contents", "total");
        enter(&mut rt);
        let st = &rt.state.ctrl.state;
        assert_eq!(st.last_search_result.as_ref().unwrap().matching_lines, 4);
        let results = std::sync::Arc::downgrade(&st.all_items);
        rt.click(action);
        settle(&mut rt);
        rt.settle_all();
        let st = &rt.state.ctrl.state;
        assert!(results.upgrade().is_none(), "{action}");
        assert!(st.active_tab().active_search_request.is_none());
        assert!(st.result_rows.is_empty() && st.last_search_result.is_none());
        assert!(st.all_items.iter().all(|i| i.content_matches.is_none()));
        assert_eq!(
            rt.state.adv_search.contents.text.is_empty(),
            action == "search-clear"
        );
    }
}

#[test]
fn mostrar_no_explorador_preserva_a_lista_mas_trocar_e_fechar_abas_a_liberam() {
    let folder = sample("busca-abas");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.update(|s, _| s.open_tab(folder.0.clone()));
    settle(&mut rt);
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    let results = std::sync::Arc::downgrade(&rt.state.ctrl.state.all_items);
    rt.click("show-results");
    rt.settle_all();
    assert_eq!(rt.state.page, pages::Page::Explorer);
    let version = rt.state.ctrl.state.load_version;
    rt.update(|s, _| s.close_tab(0));
    assert_eq!(rt.state.ctrl.state.load_version, version);
    assert!(results.upgrade().is_some());

    rt.update(|s, _| s.open_tab(folder.0.join("sub")));
    settle(&mut rt);
    assert!(results.upgrade().is_none());
    assert!(rt.state.ctrl.state.last_search_result.is_none());
    // Só os critérios ficam na aba de origem. Voltar refaz a pesquisa.
    rt.update(|s, _| s.switch_tab(0));
    settle(&mut rt);
    let st = &rt.state.ctrl.state;
    assert_eq!(st.last_search_result.as_ref().unwrap().matching_lines, 4);
    let repeated = std::sync::Arc::downgrade(&st.all_items);
    rt.update(|s, _| s.close_tab(0));
    settle(&mut rt);
    assert!(repeated.upgrade().is_none());
    assert!(rt.state.ctrl.state.result_rows.is_empty());
    assert!(rt.state.ctrl.state.last_search_result.is_none());
}

#[test]
fn aba_com_expressao_invalida_nao_herda_resultados_da_anterior() {
    let folder = sample("busca-aba-invalida");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.update(|s, _| {
        let tab = s.ctrl.state.active_tab_mut();
        tab.active_search_request = Some(SearchRequest {
            name_mode: FileNameSearchMode::RegularExpression,
            ..Default::default()
        });
        tab.search_text = "[".into();
        s.open_tab(folder.0.clone());
    });
    settle(&mut rt);
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    let st = &rt.state.ctrl.state;
    assert!(!st.result_rows.is_empty());
    let results = std::sync::Arc::downgrade(&st.all_items);
    rt.update(|s, _| s.switch_tab(0));
    let st = &rt.state.ctrl.state;
    assert!(!st.is_loading);
    assert!(results.upgrade().is_none());
    assert!(st.all_items.is_empty() && st.visible.is_empty());
    assert!(st.result_rows.is_empty() && st.last_search_result.is_none());
}

#[test]
fn limpar_formulario_sem_pesquisa_avancada_preserva_o_filtro_rapido() {
    let folder = sample("busca-filtro-rapido");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.update(|s, _| s.ctrl.set_search_text("b.rs".into()));
    settle(&mut rt);
    let version = rt.state.ctrl.state.load_version;
    rt.click("search-clear");
    rt.click(t!("Explorador", "Explorer"));
    settle(&mut rt);
    let st = &rt.state.ctrl.state;
    assert_eq!(st.load_version, version);
    assert_eq!(st.active_tab().search_text, "b.rs");
    assert_eq!(st.visible.len(), 1);
}

/// Os arquivos dos resultados que estão montados, na ordem da lista, com a contagem de linhas.
fn files(rt: &Runtime<GtApp>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| e.role == "option" && !e.exiting)
        .filter_map(|e| e.accessible_name)
        .collect()
}

fn alert(rt: &Runtime<GtApp>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("search-error") && !e.exiting)?
        .text
}

fn focused(rt: &Runtime<GtApp>) -> String {
    let focused = rt.elements().into_iter().find(|e| e.focused);
    focused.map(|e| e.path).unwrap_or_default()
}

#[test]
fn sucesso_na_pesquisa_fica_no_status_sem_cobrir_os_arquivos() {
    let folder = sample("busca-status");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    write(&mut rt, "search-name", "*.txt");
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    let status = &rt.state.ctrl.state.status;
    assert!(status.contains("3 encontrados"), "{status}");
    let elements = rt.elements();
    assert!(
        elements
            .iter()
            .any(|e| e.role == "status" && e.text.as_ref() == Some(status))
    );
    assert!(!elements.iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|text| text.contains("Pesquisa concluída"))
    }));
}

#[test]
fn searches_with_the_keyboard_and_walks_the_results() {
    let folder = sample("busca-teclado");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    let base = folder.0.file_name().unwrap().to_string_lossy();
    write(&mut rt, "search-name", "*.txt");
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    let found = files(&rt);
    let one = t!("1 linha", "1 line");
    let two = t!("2 linhas", "2 lines");
    assert_eq!(found.len(), 2);
    assert!(
        found[0].starts_with(&format!("a.txt {two} {base} ")),
        "{found:?}"
    );
    assert!(
        found[1].starts_with(&format!(
            "c.txt {one} {base}{}sub ",
            std::path::MAIN_SEPARATOR
        )),
        "{found:?}"
    );

    // Marca o primeiro, pula as linhas de texto e volta.
    let marked = |rt: &Runtime<GtApp>| rt.state.current_result();
    let list = rt.find("results-list").unwrap();
    rt.secondary_down(list.0, list.1);
    rt.secondary_up(list.0, list.1);
    assert_eq!(marked(&rt), None, "a área vazia não marca nada");
    rt.click("r0");
    assert_eq!(marked(&rt), Some(0));
    press(&mut rt, Key::Down, Mods::NONE);
    assert_eq!(marked(&rt), Some(4), "cabeçalho, duas linhas e o espaço");
    press(&mut rt, Key::Down, Mods::NONE);
    assert_eq!(marked(&rt), Some(4), "o último fica");
    press(&mut rt, Key::Up, Mods::NONE);
    assert_eq!(marked(&rt), Some(0));

    // Uma pesquisa nova não herda a marca.
    write(&mut rt, "search-name", "x");
    enter(&mut rt);
    assert_eq!(marked(&rt), None);
    assert!(files(&rt).is_empty());
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.text.as_deref() == Some(t!("Nenhum resultado", "No results")) })
    );
}

#[test]
fn the_menu_copies_the_path_and_opens_the_folder() {
    let folder = sample("busca-menu");
    let mut rt = open_search(&folder, (1200.0, 800.0), false);
    write(&mut rt, "search-contents", "o total");
    enter(&mut rt);
    let file = folder.0.join("sub").join("c.txt");
    let menu = |rt: &mut Runtime<GtApp>, item: &str| {
        let (x, y) = rt.find("r0").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.settle_all();
        rt.click_by_role("menuitem", item);
        rt.settle_all();
    };
    menu(&mut rt, t!("Copiar caminho", "Copy path"));
    let copied = rt.take_copy_request().unwrap();
    assert_eq!(copied.content().text(), file.to_string_lossy());
    assert!(rt.state.adv_search.menu.is_none());

    menu(&mut rt, t!("Duplicar", "Duplicate"));
    settle(&mut rt);
    let duplicate = folder.0.join("sub").join("c (2).txt");
    assert_eq!(
        std::fs::read(duplicate).unwrap(),
        std::fs::read(&file).unwrap()
    );
    assert!(rt.state.adv_search.menu.is_none());
    assert!(!folder.0.join("c (2).txt").exists());

    menu(
        &mut rt,
        t!("Abrir pasta do arquivo", "Open containing folder"),
    );
    settle(&mut rt);
    let st = &rt.state.ctrl.state;
    assert!(rt.state.page == pages::Page::Explorer);
    assert_eq!(st.active_tab().current_path, folder.0.join("sub"));
    let selected: Vec<&PathBuf> = rt
        .state
        .selected
        .iter()
        .map(|&i| &st.all_items[i].full_path)
        .collect();
    assert_eq!(selected, [&file]);
}

/// Os nomes dos arquivos na tela, na ordem da lista.
fn names(rt: &Runtime<GtApp>) -> Vec<String> {
    let first = |file: String| file.split(' ').next().unwrap().to_owned();
    files(rt).into_iter().map(first).collect()
}

#[test]
fn the_columns_sort_the_files_with_their_lines() {
    let folder = sample("busca-colunas");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    assert_eq!(
        names(&rt),
        ["a.txt", "b.rs", "c.txt"],
        "pela pasta e pelo nome"
    );
    rt.click("r0");
    rt.click("header/size");
    rt.settle_all();
    assert_eq!(names(&rt), ["a.txt", "b.rs", "c.txt"], "19, 15 e 8 bytes");
    rt.click("header/size");
    rt.settle_all();
    assert_eq!(names(&rt), ["c.txt", "b.rs", "a.txt"]);
    // c.txt, linha, espaço, b.rs, linha, espaço, a.txt: a marca foi com o arquivo.
    assert_eq!(rt.state.current_result(), Some(6));
    // O Explorador continua na ordem dele, e a exportação sai como está na tela.
    let st = &rt.state.ctrl.state;
    assert_eq!(st.active_tab().sort_column, SortColumn::Name);
    let out = folder.0.join("lista.saida");
    // Com o diálogo de salvar aberto a pessoa ainda pode sair da pesquisa.
    rt.update(|s, _| {
        let purpose = s.results_to_export(false);
        s.exit_search();
        s.apply_dialog(purpose, out.clone());
    });
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    let listed = loop {
        match std::fs::read_to_string(&out) {
            Ok(text) if text.contains("a.txt") => break text,
            _ => assert!(Instant::now() < limit, "a exportação não terminou"),
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let place = |name: &str| listed.find(name).unwrap();
    assert!(
        place("c.txt") < place("b.rs") && place("b.rs") < place("a.txt"),
        "{listed}"
    );
}

#[test]
fn the_location_shows_in_any_window() {
    let folder = sample("busca-local");
    for (window, chosen) in [(480.0, None), (560.0, Some(700)), (1000.0, Some(700))] {
        let mut rt = open_search(&folder, (window, 800.0), true);
        rt.update(|s, _| {
            if let Some(width) = chosen {
                let widths = &mut s.ctrl.state.settings.column_widths;
                widths.insert("location".into(), width);
            }
        });
        write(&mut rt, "search-contents", "total");
        enter(&mut rt);
        let title = |id: &str| rt.find(&format!("header/{id}"));
        assert!(title("location").is_some(), "{window} px, {chosen:?}");
        let all = rt.elements();
        let list = all.iter().find(|e| e.path.ends_with("results-list"));
        let name = all.iter().find(|e| e.path.ends_with("header/name"));
        let (list, name) = (list.unwrap().rect, name.unwrap().rect);
        let last = all.iter().filter(|e| e.path.contains("/header/"));
        let end = last.map(|e| e.rect[0] + e.rect[2]).fold(0.0, f32::max);
        assert!(name[2] >= 199.0, "{window} px: nome com {}", name[2]);
        assert!(
            end <= list[0] + list[2] + 0.5,
            "{window} px: passou da lista"
        );
    }
}

#[test]
fn the_file_stays_under_the_headings_when_long_lines_scroll() {
    let folder = Folder::new("busca-lado");
    let long = format!("total {}\n", "x".repeat(1500));
    std::fs::write(folder.0.join("a.txt"), long).unwrap();
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    let left = |rt: &Runtime<GtApp>, end: &str| {
        let found = rt.elements().into_iter().find(|e| e.path.ends_with(end));
        found.map(|e| (e.rect[0], e.rect[2])).unwrap()
    };
    let same = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.6 && (a.1 - b.1).abs() < 0.6;
    for side in [0.0, -300.0] {
        let (x, y) = rt.find("results-list").unwrap();
        rt.wheel_xy(x, y, side, 0.0);
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        for id in ["name", "location", "modified", "size"] {
            let (title, cell) = (format!("header/{id}"), format!("r0/#0/{id}"));
            let (title, cell) = (left(&rt, &title), left(&rt, &cell));
            assert!(same(title, cell), "{id}, {side}: {title:?} e {cell:?}");
        }
    }
}

#[test]
fn a_result_drags_out_as_a_file() {
    let folder = sample("busca-arrasto");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    write(&mut rt, "search-contents", "let total");
    enter(&mut rt);
    let (x, y) = rt.find("r0").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 20.0, y);
    let out = rt.take_drag_out().expect("o sistema assume o arrasto");
    assert_eq!(out.item.paths(), [folder.0.join("b.rs")]);
}

#[test]
fn a_wrong_criterion_says_what_to_fix_next_to_the_field() {
    let folder = sample("busca-erro");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.click("search-start");
    rt.settle_all();
    assert!(alert(&rt).is_some(), "sem nenhum critério");
    assert!(focused(&rt).contains("search-name"));

    // Escrever limpa o erro; uma expressão inválida aponta o campo dela.
    write(&mut rt, "search-contents", "abc(");
    rt.settle_all();
    assert_eq!(alert(&rt), None);
    rt.update(|s, _| s.adv_search.contents_mode = ContentSearchMode::RegularExpression);
    rt.click("search-start");
    rt.settle_all();
    assert!(alert(&rt).unwrap().contains("abc("));
    assert!(focused(&rt).contains("search-contents"));
    assert_eq!(
        rt.state.adv_search.error.as_ref().unwrap().0,
        Criterion::Contents
    );
    rt.update(|s, _| {
        s.adv_search.name.replace_text("[");
        s.adv_search.name_mode = FileNameSearchMode::RegularExpression;
        s.adv_search.contents_mode = ContentSearchMode::Literal;
    });
    rt.click("search-start");
    assert_eq!(
        rt.state.adv_search.error.as_ref().unwrap().0,
        Criterion::Name
    );

    rt.click("search-clear");
    rt.settle_all();
    assert_eq!(alert(&rt), None);
    assert!(rt.state.adv_search.to_request().is_err());
}

/// Troca o texto de um campo de data.
fn write_date(rt: &mut Runtime<GtApp>, field: &str, words: &str) {
    rt.click(field);
    press(rt, Key::Text("a".into()), Mods::CTRL);
    press(rt, Key::Text(words.into()), Mods::NONE);
}

#[test]
fn dates_become_periods_and_half_a_date_is_an_error() {
    let folder = sample("busca-datas");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.click("search-more-trigger");
    rt.settle_all();
    write_date(&mut rt, "modified-from", "31");
    enter(&mut rt);
    assert!(alert(&rt).unwrap().contains("31/12/2025"));
    assert!(focused(&rt).contains("modified-from"));

    write_date(&mut rt, "modified-from", "31/12/2025");
    write_date(&mut rt, "modified-to", "01/12/2025");
    enter(&mut rt);
    let message = alert(&rt).expect("o fim vem antes do começo");
    assert!(!message.contains("de de "), "{message}");

    write_date(&mut rt, "modified-to", "15/01/2026");
    enter(&mut rt);
    assert_eq!(alert(&rt), None);
    let st = &rt.state.ctrl.state;
    let request = st.active_tab().active_search_request.as_ref().unwrap();
    let days = [Date::constant(2025, 12, 31), Date::constant(2026, 1, 15)].map(Some);
    assert_eq!(request.modified, DateRange::new(days[0], days[1]));
    assert_eq!(request.created, DateRange::default());
}

/// O que a pessoa digita vale como está, nos dois idiomas; o que não existe é recusado.
#[test]
fn a_typed_date_is_read_as_written_or_refused() {
    let day = |y, m, d| Some(Date::constant(y, m, d));
    for (typed, expected) in [
        ("29/02/2024", Ok(day(2024, 2, 29))),
        ("05/06/2026", Ok(day(2026, 6, 5))),
        ("2025-12-31", Ok(day(2025, 12, 31))),
        ("  ", Ok(None)),
        ("31/02/2025", Err(())),
        ("01/01/25", Err(())),
        ("12/31/2025", Err(())),
    ] {
        let field = TextEdit::new(typed);
        assert_eq!(date_of(&field).map_err(drop), expected, "{typed}");
    }
    // Uma data nova por cima da que estava no campo.
    let folder = sample("busca-data-trocada");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.click("search-more-trigger");
    rt.settle_all();
    for typed in ["10/02/2025", "31/03/2025"] {
        write_date(&mut rt, "modified-from", typed);
        assert_eq!(rt.state.adv_search.dates[0].text.as_str(), typed);
    }
}

#[test]
fn the_calendar_fills_the_date_and_gives_the_focus_back() {
    let folder = sample("busca-calendario");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    rt.click("search-more-trigger");
    rt.settle_all();
    write_date(&mut rt, "modified-from", "10/02/2025");
    press(&mut rt, Key::Tab, Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    rt.settle_all();
    assert!(focused(&rt).contains("modified-from-calendar-day-2025-02-10"));
    let tab = rt.state.ctrl.state.active_tab();
    assert!(tab.active_search_request.is_none(), "o botão não pesquisa");
    press(&mut rt, Key::Right, Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    rt.settle_all();
    assert_eq!(rt.state.adv_search.dates[0].text.as_str(), "11/02/2025");
    assert!(focused(&rt).contains("modified-from-picker"));
    assert!(!rt.state.adv_search.calendars[0].is_picker_open());

    // Esc fecha sem mudar a data; sem data válida, o calendário abre em hoje.
    press(&mut rt, Key::Enter, Mods::NONE);
    rt.settle_all();
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.settle_all();
    assert!(!rt.state.adv_search.calendars[0].is_picker_open());
    assert_eq!(rt.state.adv_search.dates[0].text.as_str(), "11/02/2025");
    rt.click("modified-to-picker");
    let shown = rt.state.adv_search.calendars[1].picker().unwrap().year();
    assert!(shown >= 2026, "{shown}");
}

#[test]
fn a_huge_result_mounts_only_what_is_visible() {
    check_large_content_search(600);
}

#[test]
#[ignore = "Teste de carga com 6 milhões de linhas, usa cerca de 1 GiB de RAM"]
fn content_search_exceeds_the_old_384_mib_preview_limit() {
    check_large_content_search(30_000);
}

fn check_large_content_search(count: usize) {
    const LINES: usize = 200;
    let folder = Folder::new(&format!("busca-enorme-{count}"));
    let line = "total\n".repeat(LINES);
    for i in 0..count {
        std::fs::write(folder.0.join(format!("f{i:03}.txt")), &line).unwrap();
    }
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    write(&mut rt, "search-contents", "total");
    enter(&mut rt);
    let st = &rt.state.ctrl.state;
    let result = st.last_search_result.as_ref().unwrap();
    assert!(!result.truncated && !result.cancelled);
    assert_eq!(st.all_items.len(), count);
    assert_eq!(result.matching_lines, (count * LINES) as u64);
    let rows = st.result_rows.len();
    assert_eq!(rows, count * (LINES + 2) - 1);
    assert!(rt.elements().len() < 600, "{}", rt.elements().len());
    // Rola até o fim e volta ao começo na pesquisa seguinte.
    let (x, y) = rt.find("results-list").unwrap();
    rt.wheel(x, y, -2e8);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    let last = format!("r{}", rows - 1);
    assert!(rt.find(&last).is_some(), "a última parte aparece");
    write(&mut rt, "search-name", "f00*");
    enter(&mut rt);
    assert!(rt.find("r0").is_some(), "a pesquisa nova começa do topo");
}

#[test]
fn the_search_page_passes_the_accessibility_audit() {
    let folder = sample("busca-auditoria");
    let mut problems = Vec::new();
    for (dark, width) in [
        (false, 1200.0),
        (true, 1200.0),
        (false, 500.0),
        (true, 800.0),
    ] {
        let mut rt = open_search(&folder, (width, 800.0), dark);
        let mut check = |rt: &mut Runtime<GtApp>, place: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            for issue in rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true)) {
                problems.push(format!("{place}, escuro={dark}, {width} px: {issue:?}"));
            }
        };
        check(&mut rt, "vazia");
        rt.click("search-start");
        rt.update(|s, _| s.adv_search.more = true);
        check(&mut rt, "erro e datas");
        rt.update(|s, tx| s.open_calendar(0, tx));
        check(&mut rt, "calendário");
        press(&mut rt, Key::Escape, Mods::NONE);
        rt.update(|s, _| s.adv_search.more = false);
        write(&mut rt, "search-contents", "total");
        enter(&mut rt);
        rt.update(|s, _| s.mark_result(0));
        // O aviso de pesquisa concluída, que não é desta página, some em 5 s.
        for _ in 0..6 * 60 {
            rt.frame(1.0 / 60.0);
        }
        check(&mut rt, "resultados");
        let (x, y) = rt.find("r0").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        check(&mut rt, "menu");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Mede a lista com uma pasta de verdade: `GT_BENCH_SRC=pasta cargo test --release bench_list --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn bench_list() {
    let folder = PathBuf::from(std::env::var_os("GT_BENCH_SRC").unwrap());
    let mut rt = open(&folder, (1500.0, 800.0), true);
    rt.update(|s, _| s.page = pages::Page::Search);
    rt.settle_all();
    write(&mut rt, "search-name", "*.*");
    write(&mut rt, "search-contents", "no-undo");
    enter(&mut rt);
    let rows = rt.state.ctrl.state.result_rows.len();
    let (x, y) = rt.find("results-list").unwrap();
    let mut times: Vec<f64> = (0..200)
        .map(|_| {
            rt.wheel(x, y, -432.0);
            let start = Instant::now();
            rt.frame(1.0 / 60.0);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "{rows} linhas: mediana {:.3} ms, pior {:.3} ms",
        times[100], times[199]
    );
}

#[test]
fn pesquisa_longa_pula_ate_o_proximo_arquivo_sem_montar_todas_as_linhas() {
    use crate::core::models::{ContentMatchLine, ContentSearchSummary, ExplorerItem};
    use crate::core::search_results::ResultRows;
    use crate::gui::filelist::KEY_COUNT;
    let folder = sample("busca-longa");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    let mut first = ExplorerItem::from_path(&folder.0.join("a.txt")).unwrap();
    let last = ExplorerItem::from_path(&folder.0.join("b.rs")).unwrap();
    first.content_matches = Some(ContentSearchSummary {
        matching_lines: 10_000,
        lines: (1..=10_000)
            .map(|line_number| ContentMatchLine {
                line_number,
                text: "encontrado".into(),
                matches: vec![(0, 10)],
            })
            .collect(),
        preview_truncated: false,
    });
    rt.update(|s, _| {
        let st = &mut s.ctrl.state;
        st.active_tab_mut().active_search_request = Some(SearchRequest::default());
        st.all_items = std::sync::Arc::new(vec![first, last]);
        st.visible = std::sync::Arc::new(vec![0, 1]);
        st.result_rows = ResultRows::build(&st.all_items, &st.visible, st.result_order);
    });
    KEY_COUNT.with(|n| n.set(0));
    settle(&mut rt);
    let count = KEY_COUNT.with(|n| n.get());
    assert!(count < 2000, "{count} chaves na abertura dos resultados");
    rt.click("r0");
    press(&mut rt, Key::Down, Mods::NONE);
    rt.settle_all();
    assert_eq!(rt.state.current_result(), Some(10002));
    assert!(rt.find("r10002").is_some(), "fim da pesquisa");
    press(&mut rt, Key::Up, Mods::NONE);
    rt.settle_all();
    assert_eq!(rt.state.current_result(), Some(0));
    assert!(rt.find("r0").is_some(), "início da pesquisa");
}

#[test]
fn ordenar_lista_grande_nao_bloqueia_nem_substitui_uma_nova_busca() {
    use crate::core::models::ExplorerItem;
    use crate::core::search_results::ResultRows;
    use crate::gui::desktop::DialogPurpose;

    let folder = sample("ordenacao-grande");
    let mut rt = open_search(&folder, (1200.0, 800.0), true);
    let file = ExplorerItem::from_path(&folder.0.join("a.txt")).unwrap();
    const N: usize = 25_001;
    rt.update(|s, _| {
        let st = &mut s.ctrl.state;
        st.all_items = (0..N)
            .map(|i| ExplorerItem {
                name: format!("{i:05}.txt"),
                full_path: folder.0.join(format!("{i:05}.txt")),
                size: i as u64,
                ..file.clone()
            })
            .collect::<Vec<_>>()
            .into();
        st.visible = (0..N).collect::<Vec<_>>().into();
        st.active_tab_mut().active_search_request = Some(SearchRequest::default());
        st.result_rows = ResultRows::build(&st.all_items, &st.visible, st.result_order);
        s.mark_result(0);
    });
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    let (x, y) = rt.find("results-list").unwrap();
    rt.wheel_xy(x, y, 0.0, -1600.0);
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    assert!(
        rt.state.adv_search.viewport.0 > 0.0,
        "vista {:?}, r0={:?}",
        rt.state.adv_search.viewport,
        rt.find("r0")
    );
    rt.update(|s, _| {
        s.sort_results(SortColumn::Size);
        assert_eq!(
            s.ctrl.state.result_rows.file_at(0),
            Some(0),
            "o clique deve voltar antes de trocar as linhas"
        );
        s.sort_results(SortColumn::Name);
        s.sort_results(SortColumn::Name);
        s.mark_result(2);
        let DialogPurpose::ExportResults { files, .. } = s.results_to_export(false) else {
            panic!()
        };
        assert_eq!(files[0], 0, "a exportação usa a ordem ainda na tela");
    });
    let limit = Instant::now() + std::time::Duration::from_secs(10);
    while rt.state.ctrl.state.result_order != (SortColumn::Name, false) {
        assert!(Instant::now() < limit);
        rt.frame(1.0 / 60.0);
    }
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("r0").is_some());
    assert!(files(&rt).iter().any(|name| name.starts_with("25000.txt ")));
    let st = &rt.state.ctrl.state;
    assert_eq!(st.result_rows.file_at(0), Some(N - 1));
    assert_eq!(
        st.result_rows.file_at(rt.state.current_result().unwrap()),
        Some(1)
    );
    rt.update(|s, _| {
        s.sort_results(SortColumn::Size);
        s.ctrl
            .start_advanced_search(SearchRequest {
                name_query: "b.rs".into(),
                ..Default::default()
            })
            .unwrap();
    });
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.result_rows.files().count(), 1);
    assert_eq!(rt.state.ctrl.state.all_items[0].name, "b.rs");
    assert!(rt.state.adv_search.sorting.is_none());
}
