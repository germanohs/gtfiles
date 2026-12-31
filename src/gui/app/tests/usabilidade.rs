//! Fluxos de uso na janela mínima e em telas largas.
use super::*;
use crate::core::search_query::SearchRequest;

fn rect(rt: &Runtime<GtApp>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("faltou {key}"))
        .rect
}

#[test]
fn paginar_usa_a_altura_da_lista_e_mantem_uma_linha_de_referencia() {
    let dir = Folder::new("pagina-lista");
    for i in 0..160 {
        dir.file(&format!("arquivo-{i:03}.txt"));
    }
    let mut rt = open(&dir.0, (480., 420.), true);
    for (w, h, painel) in [
        (480., 420., false),
        (1200., 950., false),
        (1200., 950., true),
    ] {
        rt.set_viewport((w, h), 1.);
        rt.update(|s, _| s.ops_open = painel);
        rest(&mut rt);
        press(&mut rt, Key::Home, Mods::NONE);
        rest(&mut rt);
        let height = rect(&rt, "list-scroll")[3];
        let step = ((height / rt.state.row_height()).floor() as usize)
            .saturating_sub(1)
            .max(1);
        press(&mut rt, Key::PageDown, Mods::NONE);
        assert_eq!(
            rt.state.cursor_row,
            Some(step),
            "{w}×{h} painel={painel} altura={height}"
        );
        press(&mut rt, Key::PageDown, SHIFT);
        assert_eq!(rt.state.selected.len(), step + 1);
        press(&mut rt, Key::PageUp, Mods::NONE);
        assert_eq!(rt.state.cursor_row, Some(step));
    }
}

#[test]
fn detalhes_so_aparece_quando_cabe_e_respeita_a_preferencia_ao_redimensionar() {
    let dir = Folder::new("detalhes-responsivo");
    let mut rt = open_with(
        ExplorerSettings {
            last_tabs: vec![dir.0.to_string_lossy().into_owned()],
            window_width: 800,
            show_details_panel: true,
            ..Default::default()
        },
        (800., 620.),
        true,
    );
    assert!(rt.find("details").is_none());
    assert!(
        rt.find("details-toggle").is_none(),
        "nenhum botão sem efeito"
    );
    rt.set_viewport((1280., 760.), 1.);
    rest(&mut rt);
    assert!(
        rt.find("details").is_some(),
        "vale a largura atual da janela"
    );
    rt.click("details-toggle");
    rest(&mut rt);
    assert!(rt.find("details").is_none());
    assert!(!rt.state.ctrl.state.settings.show_details_panel);
    rt.click("details-toggle");
    assert!(rt.state.ctrl.state.settings.show_details_panel);
    assert!(rt.find("details").is_some());
}

#[test]
fn busca_e_comandos_mantem_o_lugar_e_nao_cobrem_a_lista() {
    let dir = Folder::new("barra-compacta");
    dir.file("um.txt");
    for width in [
        480., 500., 600., 680., 700., 760., 800., 950., 1000., 1150., 1200., 1440.,
    ] {
        let mut rt = open(&dir.0, (width, 420.), true);
        let y = rect(&rt, "commands")[1];
        let search_y = rect(&rt, "search")[1];
        for key in ["search-subfolders", "advanced-search"] {
            let [x, top, w, _] = rect(&rt, key);
            assert!(
                (top - search_y).abs() < 6. && x + w <= width + 1.,
                "{key}, {width}"
            );
        }
        for key in [
            "new-folder",
            "cut",
            "copy",
            "paste",
            "rename-command",
            "delete",
            "compress",
            "properties",
            "permissions",
            "copy-path",
            "extract-folder",
            "show-hidden",
            "operations-toggle",
        ] {
            let [x, top, w, h] = rect(&rt, key);
            assert!(
                (top - y).abs() < 6. && x >= 0. && w >= 24. && h >= 24. && x + w <= width + 1.,
                "{key}, {width}, pos={x},{top} tam={w}×{h}, y={y}"
            );
        }
        let before = rect(&rt, "list")[1];
        rt.update(|s, _| {
            s.ctrl.state.active_tab_mut().active_search_request = Some(SearchRequest::default());
            s.ctrl.state.is_searching = true;
            s.ctrl.state.is_loading = true;
            s.search.replace_text("um");
        });
        rest(&mut rt);
        assert_eq!(
            rect(&rt, "list")[1],
            before,
            "a busca não deve empurrar os arquivos em {width}"
        );
        for key in ["stop-search", "exit-search", "search-results"] {
            let [x, _, w, _] = rect(&rt, key);
            assert!(x + w <= width + 1. && w >= 24., "{key} em {width}");
        }
    }
}

#[test]
fn a_barra_reflete_o_escopo_da_pesquisa_exibida_mesmo_se_o_padrao_for_outro() {
    let dir = Folder::new("escopo-rapido");
    dir.file("um.txt");
    std::fs::write(dir.folder("sub").join("dois.txt"), "outra nota").unwrap();
    let mut rt = open(&dir.0, (900., 600.), false);
    rt.update(|s, _| {
        s.ctrl
            .start_advanced_search(SearchRequest {
                name_query: "*.txt".into(),
                search_subfolders: false,
                ..Default::default()
            })
            .unwrap()
    });
    settle(&mut rt);
    assert!(rt.state.ctrl.state.settings.search_subfolders);
    assert_eq!(rt.state.ctrl.state.visible.len(), 1);
    rt.click("search-subfolders");
    settle(&mut rt);
    let st = &rt.state.ctrl.state;
    assert_eq!(st.visible.len(), 2);
    assert!(
        st.active_tab()
            .active_search_request
            .as_ref()
            .unwrap()
            .search_subfolders
    );
    rt.click("search-subfolders");
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.visible.len(), 1);
}

#[test]
fn a_barra_copia_caminhos_inteiros_com_espacos_e_varias_extensoes_como_texto() {
    let dir = Folder::new("barra-caminho");
    let src = dir.file("Orçamento final.2026.xlsx");
    let other = dir.file("pasta compactada.tar.gz");
    let mut rt = open(&dir.0, (1280., 720.), true);
    let clip = kit_rune::rune::clipboard::memory();
    rt.use_clipboard(&clip);
    let disabled = |rt: &Runtime<GtApp>, key| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap()
            .disabled
    };
    assert!(disabled(&rt, "copy-path"));
    assert!(disabled(&rt, "extract-folder"));
    rt.update(|s, _| {
        let i = s
            .ctrl
            .state
            .all_items
            .iter()
            .position(|item| item.full_path == src)
            .unwrap();
        s.selected.insert(i);
        s.ctrl.state.clipboard_paths.push(src.clone());
        s.clipboard_cut = true;
    });
    rest(&mut rt);
    rt.click("copy-path");
    rest(&mut rt);
    assert_eq!(clip.text().unwrap().as_str(), src.to_str().unwrap());
    assert!(!rt.state.clipboard_cut);
    assert!(rt.state.ctrl.state.clipboard_paths.is_empty());
    assert!(disabled(&rt, "extract-folder"));
    rt.update(|s, _| s.select_all());
    rest(&mut rt);
    assert!(disabled(&rt, "extract-folder"));
    rt.click("copy-path");
    rest(&mut rt);
    let copied = clip.text().unwrap();
    assert_eq!(copied.lines().count(), 2);
    for file in [src, other] {
        assert!(copied.lines().any(|line| Some(line) == file.to_str()));
    }
}

#[test]
fn atalho_extrai_um_zip_real_para_pasta_com_nome_do_arquivo() {
    use crate::app::archive::SevenZipIntegration;
    let Ok(exe) = SevenZipIntegration::find_executable() else {
        return;
    };
    let dir = Folder::new("barra-extrair");
    let file = dir.file("nota.txt");
    let archive = dir.0.join("Arquivo versão.4.zip");
    let out = std::process::Command::new(exe)
        .current_dir(&dir.0)
        .args(["a", "-tzip"])
        .arg(&archive)
        .arg("nota.txt")
        .output()
        .unwrap();
    assert!(out.status.success());
    std::fs::remove_file(&file).unwrap();
    let mut rt = open(&dir.0, (1200., 720.), true);
    press(&mut rt, Key::Home, Mods::NONE);
    rest(&mut rt);
    rt.click("extract-folder");
    settle(&mut rt);
    assert_eq!(
        std::fs::read_to_string(dir.0.join("Arquivo versão.4/nota.txt")).unwrap(),
        "nota.txt"
    );
    assert!(!file.exists());
    assert!(archive.exists());
    assert_eq!(rt.state.ctrl.state.operations[0].error_count, 0);
}

#[test]
fn a_barra_aceita_preferencias_antigas_persiste_alteracoes_e_restaura_os_padroes() {
    let folder = Folder::new("barra-salva");
    let config = folder.0.join("teste.conf");
    let original =
        serde_json::json!({"LastTabs":[folder.0],"ThemeMode":"Dark","Favorites":["/tmp"]});
    std::fs::write(&config, original.to_string()).unwrap();
    let settings = ExplorerSettings::load_from(&config);
    assert!(settings.record_history && settings.toolbar_commands.is_none());
    let mut rt = open_with(settings, (1250., 2000.), true);
    for key in ["permissions", "extract-folder", "copy-path"] {
        assert!(rt.find(key).is_some());
    }
    assert!(rt.find("open-history").is_none());
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    for key in [
        "toolbar-permissions",
        "toolbar-extract-folder",
        "toolbar-copy-path",
        "toolbar-open-history",
        "toolbar-new-file",
        "save-operation-history",
    ] {
        rt.click(key);
        rest(&mut rt);
    }
    rt.state.ctrl.state.settings.save_to(&config).unwrap();
    drop(rt);
    let settings = ExplorerSettings::load_from(&config);
    assert!(!settings.record_history);
    assert_eq!(settings.favorites, ["/tmp"]);
    let mut rt = open_with(settings, (1250., 2000.), false);
    for key in ["permissions", "extract-folder", "copy-path"] {
        assert!(rt.find(key).is_none());
    }
    assert!(rt.find("open-history").is_some());
    rt.click("new-file");
    rest(&mut rt);
    assert!(rt.find("modal-text").is_some());
    press(&mut rt, Key::Escape, Mods::NONE);
    rest(&mut rt);
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    rt.click("toolbar-defaults");
    rest(&mut rt);
    assert!(rt.state.ctrl.state.settings.toolbar_commands.is_none());
    assert!(!rt.state.ctrl.state.settings.record_history);
    rt.click(t!("Explorador", "Explorer"));
    rest(&mut rt);
    assert!(rt.find("open-history").is_none());
    for key in ["permissions", "extract-folder", "copy-path"] {
        assert!(rt.find(key).is_some());
    }
}

#[test]
fn personalizar_inclusive_ocultar_tudo_mantem_os_botoes_e_a_lista_no_lugar() {
    let dir = Folder::new("barra-todos");
    dir.file("a.zip");
    let mut rt = open(&dir.0, (480., 420.), true);
    let keys: Vec<_> = ToolbarAction::GROUPS
        .into_iter()
        .flatten()
        .map(|a| a.info().0.to_owned())
        .collect();
    rt.update(|s, _| s.ctrl.state.settings.toolbar_commands = Some(keys.clone()));
    for width in [
        480., 500., 640., 740., 800., 930., 1000., 1100., 1200., 1450., 1920.,
    ] {
        rt.set_viewport((width, 420.), 1.);
        rest(&mut rt);
        let list = rect(&rt, "list");
        assert!(
            list[3] >= 100.,
            "a lista ainda precisa de espaço em {width}: {list:?}"
        );
        for key in &keys {
            if key == "details-toggle" && rt.find(key).is_none() {
                continue;
            }
            let [x, y, w, h] = rect(&rt, key);
            assert!(
                x >= 0. && x + w <= width + 1. && y + h <= list[1] + 1.,
                "{width} {key} {x},{y} {w}×{h}"
            );
        }
    }
    rt.update(|s, _| s.ctrl.state.settings.toolbar_commands = Some(Vec::new()));
    rest(&mut rt);
    assert!(rt.find("commands").is_none());
    assert!(rt.find("search").is_some());
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    assert!(rt.find("toolbar-defaults").is_some());
}

#[test]
fn clique_direito_na_barra_mostra_a_personalizacao_mesmo_na_janela_pequena() {
    let dir = Folder::new("barra-ajuste");
    for (width, height) in [(480., 420.), (800., 620.), (1280., 720.)] {
        let mut rt = open(&dir.0, (width, height), true);
        let [x, y, w, h] = rect(&rt, "commands");
        rt.secondary_down(x + w - 3., y + h / 2.);
        rt.secondary_up(x + w - 3., y + h / 2.);
        settle(&mut rt);
        rest(&mut rt);
        let [_, top, _, _] = rect(&rt, "toolbar-settings");
        assert!(
            top >= 0. && top < height - 90.,
            "cartão em y={top}, janela {width}×{height}"
        );
        let [_, top, _, h] = rect(&rt, "toolbar-new-folder");
        assert!(
            top >= 0. && top + h <= height,
            "primeira opção em y={top}, janela {width}×{height}"
        );
    }
}

#[test]
fn caminhos_em_lote_seguem_a_ordem_da_lista_e_uma_nova_copia_tem_prioridade() {
    let dir = Folder::new("barra-caminhos-lote");
    for n in 0..1152 {
        dir.file(&format!("ação-{n:04}.doc.txt"));
    }
    let mut rt = open(&dir.0, (1200., 700.), true);
    let clip = kit_rune::rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.update(|s, _| {
        let visible = std::sync::Arc::make_mut(&mut s.ctrl.state.visible);
        visible.reverse();
        s.selected.extend(visible.iter().step_by(2));
    });
    rest(&mut rt);
    let state = &rt.state.ctrl.state;
    let expected = state
        .visible
        .iter()
        .step_by(2)
        .map(|&i| state.all_items[i].full_path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n");
    rt.click("copy-path");
    let until = Instant::now() + Duration::from_secs(5);
    while rt.state.path_text_request.pending() {
        rt.frame(1. / 60.);
        std::thread::yield_now();
        assert!(Instant::now() < until);
    }
    assert_eq!(clip.text().unwrap().as_str(), expected);
    rt.update(|s, tx| {
        s.select_all();
        s.copy_selected_paths(tx);
        assert!(s.path_text_request.pending());
        s.copy_path_text(tx, &[PathBuf::from("/um/novo pedido.txt")]);
    });
    rest(&mut rt);
    assert!(!rt.state.path_text_request.pending());
    assert_eq!(clip.text().unwrap().as_str(), "/um/novo pedido.txt");
}

#[test]
fn ordem_personalizada_cruza_grupos_e_persiste_ao_ocultar_e_reabrir() {
    let dir = Folder::new("ordem-barra");
    let config = dir.0.join("ordem.conf");
    let mut rt = open(&dir.0, (1250., 1500.), true);
    rt.update(|s, _| {
        s.ctrl.state.settings.toolbar_commands = Some(
            ["permissions", "new-folder", "open-history"]
                .map(String::from)
                .to_vec(),
        )
    });
    rest(&mut rt);
    assert!(rect(&rt, "new-folder")[0] < rect(&rt, "permissions")[0]);
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    assert!(rt.find("toolbar-order").is_some());
    for key in [
        "toolbar-order",
        "earlier-open-history",
        "later-new-folder",
        "toolbar-order",
        "toolbar-open-history",
        "toolbar-open-history",
    ] {
        rt.click(key);
        rest(&mut rt);
    }
    rt.state.ctrl.state.settings.save_to(&config).unwrap();
    drop(rt);
    let mut rt = open_with(ExplorerSettings::load_from(&config), (1250., 1500.), false);
    assert!(rect(&rt, "open-history")[0] < rect(&rt, "new-folder")[0]);
    assert!(rect(&rt, "new-folder")[0] < rect(&rt, "permissions")[0]);
    assert!(rt.find("cut").is_none());
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    rt.click("toolbar-order");
    rest(&mut rt);
    rt.click("toolbar-reset-order");
    rest(&mut rt);
    rt.click(t!("Explorador", "Explorer"));
    rest(&mut rt);
    assert!(rect(&rt, "new-folder")[0] < rect(&rt, "permissions")[0]);
    assert!(rect(&rt, "permissions")[0] < rect(&rt, "open-history")[0]);
    assert!(rt.find("cut").is_none());
}

#[test]
fn ordem_personalizada_atalhos_das_pontas_e_retorno_ao_padrao() {
    let dir = Folder::new("barra-pontas");
    let mut rt = open(&dir.0, (1200., 1700.), true);
    let mut click = |key: &str| {
        assert!(rt.find(key).is_some(), "faltou {key}");
        rt.click(key);
        rest(&mut rt);
    };
    click(t!("Configurações", "Settings"));
    click("toolbar-order");
    click("first-permissions");
    click("last-copy-path");
    click(t!("Explorador", "Explorer"));
    assert!(rect(&rt, "permissions")[0] < rect(&rt, "new-folder")[0]);
    assert!(rect(&rt, "operations-toggle")[0] < rect(&rt, "copy-path")[0]);
    rt.click(t!("Configurações", "Settings"));
    rest(&mut rt);
    rt.click("toolbar-order");
    rest(&mut rt);
    rt.click("toolbar-defaults");
    rest(&mut rt);
    rt.click(t!("Explorador", "Explorer"));
    rest(&mut rt);
    assert!(rect(&rt, "new-folder")[0] < rect(&rt, "permissions")[0]);
    assert!(rect(&rt, "copy-path")[0] < rect(&rt, "operations-toggle")[0]);
}

#[test]
fn ordem_personalizada_ignora_chaves_antigas_e_respeita_os_limites() {
    let mut settings = ExplorerSettings {
        toolbar_order: ["open-history", "antigo", "open-history", "permissions"]
            .map(String::from)
            .to_vec(),
        toolbar_commands: Some(
            ["copy", "permissions", "open-history"]
                .map(String::from)
                .to_vec(),
        ),
        ..Default::default()
    };
    use ToolbarAction::{Copy, History, Permissions};
    let before = settings.toolbar_order.clone();
    assert_eq!(
        ToolbarAction::visible(&settings),
        [History, Permissions, Copy]
    );
    Copy.move_to(&mut settings, 3);
    ToolbarAction::Cut.move_to(&mut settings, 0);
    History.move_to(&mut settings, 0);
    assert_eq!(settings.toolbar_order, before);
    Copy.move_to(&mut settings, 0);
    assert_eq!(
        ToolbarAction::visible(&settings),
        [Copy, History, Permissions]
    );
    History.toggle(&mut settings);
    assert_eq!(ToolbarAction::visible(&settings), [Copy, Permissions]);
    History.toggle(&mut settings);
    assert_eq!(
        ToolbarAction::visible(&settings),
        [Copy, History, Permissions]
    );
}
