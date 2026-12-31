//! Testes da página, com o mouse e o teclado como uma pessoa.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::*;
use crate::core::search_query::SearchRequest;
use crate::core::settings::{ExplorerSettings, ThemeMode};
use crate::gui::app::tests::{Folder, open, press, settle};

/// A página aberta pelo menu lateral, alta o bastante para tudo estar à vista.
fn visit(folder: &Folder, width: f32, dark: bool) -> Runtime<GtApp> {
    let mut rt = open(&folder.0, (width, 3000.0), dark);
    // Como as que vêm do disco: a primeira gravação já não converte as de versões antigas.
    rt.update(|s, _| s.ctrl.state.settings.normalize());
    rt.click(t!("Configurações", "Settings"));
    rt.frame(1.0 / 60.0);
    rt
}

fn prefs(rt: &Runtime<GtApp>) -> &ExplorerSettings {
    &rt.state.ctrl.state.settings
}

/// Abre a lista `key` e escolhe a opção `label`.
fn pick(rt: &mut Runtime<GtApp>, key: &str, label: &str) {
    rt.click(&format!("{key}-trigger"));
    rt.frame(1.0 / 60.0);
    rt.click_by_role("option", label);
    rt.frame(1.0 / 60.0);
}

/// Espera a gravação, que roda em outra thread.
fn wait(rt: &mut Runtime<GtApp>, what: &str, done: impl Fn(&Runtime<GtApp>) -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done(rt) {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
    }
    rt.frame(1.0 / 60.0);
}

#[test]
fn cada_controle_muda_a_sua_preferencia() {
    let dir = Folder::new("config");
    let mut rt = visit(&dir, 1200.0, true);
    for key in [
        "details-pane",
        "check-updates",
        "column-modified",
        "column-kind",
        "column-size",
        "search-subfolders",
    ] {
        rt.click(key);
        rt.frame(1.0 / 60.0);
    }
    let p = prefs(&rt);
    let on = [
        p.show_details_panel,
        p.check_updates,
        p.show_column_modified,
        p.show_column_kind,
        p.show_column_size,
        p.search_subfolders,
    ];
    assert_eq!(on, [false; 6]);
    rt.click("details-pane");
    assert!(prefs(&rt).show_details_panel);

    pick(&mut rt, "row-height", "36 px");
    assert_eq!(prefs(&rt).file_row_height, 36);
    pick(&mut rt, "copy-workers", "12");
    pick(&mut rt, "delete-scanners", "4");
    let threads = |rt: &Runtime<GtApp>| {
        let p = prefs(rt);
        [
            p.copy_scanners,
            p.copy_workers,
            p.delete_scanners,
            p.delete_workers,
        ]
    };
    assert_eq!(threads(&rt), [32, 12, 4, 8]);
    rt.click("preset-slow");
    assert_eq!(threads(&rt), [4, 2, 4, 4]);
    for (cpus, expected, hint) in [
        (1, [1; 4], "1 thread lógica, usa até 1 scanner e 1 worker."),
        (4, [2, 1, 2, 1], "2 scanners e 1 worker."),
        (8, [4, 2, 4, 2], "4 scanners e 2 workers."),
        (32, [8, 4, 8, 4], "8 scanners e 4 workers."),
    ] {
        rt.update(|s, _| s.threads = cpus);
        rt.frame(1.0 / 60.0);
        assert!(
            rt.elements().iter().any(|e| {
                !e.exiting && e.text.as_deref().is_some_and(|text| text.contains(hint))
            }),
            "faltou a descrição {hint}"
        );
        rt.click("preset-dev");
        assert_eq!(threads(&rt), expected);
    }
    rt.click("preset-max");
    assert!(threads(&rt).iter().all(|n| PARALLEL.contains(n)));
    rt.click("preset-default");
    assert_eq!(threads(&rt), [32, 8, 32, 8]);
    rt.click_by_role("radio", "2 s");
    assert_eq!(prefs(&rt).refresh_interval_seconds, 2);
    {
        pick(
            &mut rt,
            "write-mode",
            t!("Gravação contínua", "Continuous writing"),
        );
        assert!(prefs(&rt).continuous_write);
    }

    // Tema e cor são do kit; `sync_appearance` leva a escolha às preferências.
    rt.click_by_role("radio", t!("Claro", "Light"));
    rt.click_by_role("radio", t!("Roxo", "Purple"));
    rt.frame(1.0 / 60.0);
    assert_eq!(prefs(&rt).theme_mode, ThemeMode::Light);
    assert_eq!(prefs(&rt).accent_color, Some(0x8764B8));

    // As caixas põem e tiram itens das listas gravadas.
    rt.click("start-inicio");
    rt.click("start-rede");
    assert_eq!(prefs(&rt).start_closed, ["sistema", "rede"]);
    rt.click("terminal-clean");
    rt.click("terminal-test");
    assert_eq!(
        prefs(&rt).terminal_menu,
        ["terminal", "build_release", "test"]
    );
}

const PARALLEL: &[usize] = crate::core::settings::PARALLEL_OPTIONS;

#[test]
fn perfil_dev_preserva_gravacao_e_permite_ajustes_individuais() {
    let dir = Folder::new("config-dev");
    let mut rt = visit(&dir, 1040.0, false);
    rt.update(|s, _| {
        s.threads = 32;
        s.ctrl.state.settings.continuous_write = true;
        s.ctrl.state.settings.refresh_interval_seconds = 2;
    });
    rt.frame(1.0 / 60.0);
    let dev_selected = |rt: &Runtime<GtApp>| {
        rt.accessibility_tree().nodes.iter().find_map(|(_, node)| {
            (node.label() == Some("Maquina DEV"))
                .then(|| node.is_selected())
                .flatten()
        })
    };
    assert_eq!(dev_selected(&rt), Some(false));
    rt.click("preset-dev");
    rt.frame(1.0 / 60.0);
    assert_eq!(dev_selected(&rt), Some(true));
    pick(&mut rt, "copy-workers", "2");
    assert_eq!(dev_selected(&rt), Some(false));
    let p = prefs(&rt);
    assert_eq!((p.copy_scanners, p.copy_workers), (8, 2));
    assert_eq!((p.delete_scanners, p.delete_workers), (8, 4));
    assert!(p.continuous_write);
    assert_eq!(p.refresh_interval_seconds, 2);
}

#[test]
fn a_lista_fecha_com_esc_e_escolhe_com_o_teclado() {
    let dir = Folder::new("config-teclado");
    let mut rt = visit(&dir, 1200.0, true);
    rt.click("copy-workers-trigger");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.settings_view.open_list, Some("copy-workers"));
    press(&mut rt, Key::Escape, Mods::NONE);
    assert_eq!(rt.state.settings_view.open_list, None);
    press(&mut rt, Key::Enter, Mods::NONE);
    // Depois do mouse, a primeira seta só mostra o realce na opção atual.
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Down, Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(rt.state.settings_view.open_list, None);
    assert_eq!(prefs(&rt).copy_workers, 12);
}

#[test]
fn a_pasta_informada_recebe_o_arquivo_e_a_falha_aparece() {
    let dir = Folder::new("config-pasta");
    let mut rt = visit(&dir, 1200.0, false);
    assert!(rt.find("config-dir").is_none());
    pick(
        &mut rt,
        "config-place",
        t!("Pasta informada", "Custom folder"),
    );
    let place = dir.0.join("prefs");
    rt.click("config-dir");
    let typed = place.to_string_lossy().into_owned();
    press(&mut rt, Key::Text(typed.clone()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(prefs(&rt).config_dir.as_deref(), Some(typed.as_str()));
    let file = place.join(config_file_name());
    wait(&mut rt, "o arquivo vai para a pasta", |rt| {
        rt.state.ctrl.state.config_path == file
    });
    assert!(file.is_file());

    // Um arquivo no lugar da pasta: não dá para gravar. Sair do campo também grava.
    let blocked = dir.0.join("ocupado");
    std::fs::write(&blocked, "x").unwrap();
    rt.update(|s, _| s.settings_view.config_dir.replace_text(""));
    rt.click("config-dir");
    let typed = blocked.to_string_lossy().into_owned();
    press(&mut rt, Key::Text(typed), Mods::NONE);
    rt.click("column-size");
    wait(&mut rt, "a falha aparece junto do campo", |rt| {
        rt.find("config-error").is_some()
    });
    pick(&mut rt, "config-place", ConfigLocation::AppFolder.label());
    assert!(rt.find("config-error").is_none(), "corrigida, ela some");
    assert!(rt.find("config-dir").is_none());
}

/// Não aperta o botão: ele grava no KWin da sessão de quem roda os testes.
#[test]
fn o_resultado_da_regra_do_kde_aparece_e_pode_ser_fechado() {
    let dir = Folder::new("config-regra");
    let mut rt = visit(&dir, 1200.0, true);
    assert!(rt.find("kwin-message").is_none());
    for result in [Ok(true), Ok(false), Err("sem kwriteconfig6".to_string())] {
        rt.update(|s, _| s.settings_view.kwin_job = Request::Done(result.clone()));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.settings_view.kwin_result, Some(result));
        assert!(rt.find("kwin-message").is_some());
        rt.click("kwin-dismiss");
        rt.frame(1.0 / 60.0);
        assert!(rt.state.settings_view.kwin_result.is_none());
    }
}

#[test]
fn nada_passa_da_borda_do_que_o_contem() {
    let dir = Folder::new("config-bordas");
    for width in [1200.0, 1040.0, 500.0, 480.0] {
        let rt = visit(&dir, width, false);
        // Sem a página de onde se veio, que ainda está saindo da tela.
        let shown = rt.elements().into_iter().filter(|e| !e.exiting);
        let rects: HashMap<_, _> = shown.map(|e| (e.path, e.rect)).collect();
        for (path, [x, _, w, _]) in &rects {
            let Some([px, _, pw, _]) = path.rsplit_once('/').and_then(|(up, _)| rects.get(up))
            else {
                continue;
            };
            assert!(
                x + w <= px + pw + 1.0,
                "{width}: {path} passa {}",
                x + w - px - pw
            );
        }
    }
}

#[test]
fn a_pagina_passa_na_auditoria_de_acessibilidade() {
    let dir = Folder::new("config-a11y");
    let mut problems = Vec::new();
    for (width, dark) in [
        (1200.0, false),
        (1200.0, true),
        (500.0, false),
        (500.0, true),
    ] {
        let mut rt = visit(&dir, width, dark);
        let mut check = |rt: &mut Runtime<GtApp>, place: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
            problems.extend(
                issues
                    .iter()
                    .map(|issue| format!("{place}, {width} px, escuro={dark}: {issue:?}")),
            );
        };
        check(&mut rt, "página");
        rt.click("toolbar-order");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("first-new-folder").is_some());
        check(&mut rt, "ordem dos botões");
        rt.click("toolbar-order");
        rt.frame(1.0 / 60.0);
        rt.click("preset-dev");
        rt.frame(1.0 / 60.0);
        check(&mut rt, "Maquina DEV");
        rt.update(|s, _| {
            s.ctrl.state.settings.config_location = ConfigLocation::Manual;
            s.ctrl.state.status = "Não foi possível salvar preferências: x".into();
            s.settings_view.kwin_result = Some(Err("erro".into()));
        });
        check(&mut rt, "com erros");
        rt.click("row-height-trigger");
        check(&mut rt, "lista aberta");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// O interruptor é da caixa de busca; a pesquisa avançada tem a caixa "Subpastas" dela.
#[test]
fn as_subpastas_da_caixa_de_busca_nao_mexem_na_pesquisa_avancada() {
    let dir = Folder::new("config-subpastas");
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    std::fs::write(dir.0.join("a.txt"), "x").unwrap();
    std::fs::write(dir.0.join("sub/b.txt"), "x").unwrap();
    let mut rt = visit(&dir, 1200.0, true);
    let found = |rt: &Runtime<GtApp>| rt.state.ctrl.state.visible.len();

    let request = SearchRequest {
        name_query: "*.txt".into(),
        search_subfolders: true,
        ..Default::default()
    };
    rt.update(|s, _| s.ctrl.start_advanced_search(request).unwrap());
    settle(&mut rt);
    assert_eq!(found(&rt), 2);
    rt.click(t!("Configurações", "Settings"));
    rt.frame(1.0 / 60.0);
    rt.click("search-subfolders");
    settle(&mut rt);
    assert!(!prefs(&rt).search_subfolders);
    assert!(rt.state.page == Shown::Settings, "a página não muda");
    assert_eq!(found(&rt), 2, "o resultado continua o da pesquisa");
    let tab = rt.state.ctrl.state.active_tab();
    let request = tab.active_search_request.as_ref().unwrap();
    assert!(request.search_subfolders);

    // Sem pesquisa avançada, o filtro digitado é refeito na hora.
    rt.update(|s, _| {
        s.ctrl.clear_search();
        s.ctrl.set_search_text("txt".into());
    });
    settle(&mut rt);
    assert_eq!(found(&rt), 1);
    rt.click("search-subfolders");
    settle(&mut rt);
    assert_eq!(found(&rt), 2);
}

#[test]
fn maquina_dev_mostra_o_perfil_ativo_e_preserva_os_demais_ajustes() {
    let dir = Folder::new("config-perfil-dev");
    let mut rt = visit(&dir, 1200.0, true);
    rt.update(|s, _| {
        s.threads = 32;
        let p = &mut s.ctrl.state.settings;
        p.refresh_interval_seconds = 2;
        p.continuous_write = true;
    });
    rt.click("preset-default");
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    let button = |rt: &Runtime<GtApp>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap()
    };
    let active = button(&rt, "preset-default").fill;
    let dev = button(&rt, "preset-dev");
    assert_eq!(dev.accessible_name.as_deref(), Some("Maquina DEV"));
    assert_ne!(dev.fill, active);
    rt.click("preset-dev");
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    assert_eq!(
        (
            prefs(&rt).copy_scanners,
            prefs(&rt).copy_workers,
            prefs(&rt).delete_scanners,
            prefs(&rt).delete_workers
        ),
        (8, 4, 8, 4)
    );
    rt.frame(1.0 / 60.0);
    assert_eq!(button(&rt, "preset-dev").fill, active);
    assert_ne!(button(&rt, "preset-default").fill, active);
    let path = dir.0.join("perfil.conf");
    prefs(&rt).clone().save_to(&path).unwrap();
    let saved = ExplorerSettings::load_from(&path);
    for deleting in [false, true] {
        let op = saved.get_operation_profile(deleting);
        assert_eq!((op.scanners, op.workers), (8, 4));
        assert_eq!(op.refresh_interval_seconds, 2);
    }
    assert!(saved.continuous_write);
    assert_eq!(rt.state.active_preset(), Some("Maquina DEV"));
    pick(&mut rt, "copy-workers", "12");
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert_ne!(button(&rt, "preset-dev").fill, active);
    assert!(rt.state.active_preset().is_none());
    rt.update(|s, _| {
        s.ctrl.state.settings = saved;
        s.page = Shown::Explorer;
    });
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    assert!(rt.elements().iter().any(|e| {
        !e.exiting
            && e.path.contains("/status/")
            && e.text
                .as_deref()
                .is_some_and(|text| text.contains("Maquina DEV"))
    }));
}

#[test]
fn historico_valida_prazo_e_so_muda_apos_aplicar_com_sucesso() {
    let dir = Folder::new("config-historico");
    let mut rt = visit(&dir, 1200.0, true);
    let base = dir.0.join("destino");
    rt.update(|s, _| {
        s.ctrl
            .start_history(dir.0.join("old/history.sqlite3"))
            .unwrap();
        s.apply_dialog(desktop::DialogPurpose::HistoryFolder, base.clone());
        s.settings_view.history_days.replace_text("-3");
    });
    rt.click("history-apply");
    assert!(rt.state.settings_view.history_error.is_some());
    assert_eq!(prefs(&rt).history_retention_days, 0);
    assert!(prefs(&rt).history_dir.is_none());
    rt.update(|s, _| s.settings_view.history_days.replace_text("30"));
    rt.click("history-apply");
    wait(&mut rt, "grava prazo", |rt| {
        prefs(rt).history_retention_days == 30
    });
    assert_eq!(prefs(&rt).history_dir.as_deref(), base.to_str());
    let file = rt.state.ctrl.history.as_ref().unwrap().path.clone();
    assert!(file.starts_with(base.join("Historico")) && file.is_file());
    rt.update(|s, _| s.apply_dialog(desktop::DialogPurpose::HistoryFolder, file.clone()));
    rt.click("history-apply");
    wait(&mut rt, "recusa destino inválido", |rt| {
        rt.state.settings_view.history_error.is_some()
    });
    assert_eq!(prefs(&rt).history_dir.as_deref(), base.to_str());
    assert_eq!(rt.state.ctrl.history.as_ref().unwrap().path, file);
    rt.click("history-default");
    assert!(rt.state.settings_view.history_dir.text.is_empty());
}
