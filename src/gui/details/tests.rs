//! O painel de detalhes e a prévia, com o mouse e o teclado.
use std::time::{Duration, Instant};

use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use crate::gui::app::GtApp;
use crate::gui::app::tests::{Folder, open, press, settle};

/// Roda a janela até `done`: a resposta vem de outra thread.
pub(in crate::gui) fn wait(rt: &mut Runtime<GtApp>, what: &str, done: fn(&GtApp) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    while !done(&rt.state) {
        assert!(Instant::now() < limit, "não chegou: {what}");
        std::thread::sleep(Duration::from_millis(2));
        rt.frame(1.0 / 60.0);
    }
    rt.frame(1.0 / 60.0);
}

/// Falha se um leitor de tela ou o contraste tiver problema na tela atual.
pub(in crate::gui) fn audit(rt: &mut Runtime<GtApp>, place: &str) {
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
    assert!(issues.is_empty(), "{place}: {issues:#?}");
}

fn preview_ready(app: &GtApp) -> bool {
    let preview = app.details.preview.as_ref();
    preview.is_some_and(|preview| preview.result().is_some())
}

/// Uma foto, um texto e uma subpasta; na lista, a pasta vem primeiro.
fn sample(name: &str) -> Folder {
    let dir = Folder::new(name);
    let pixels = kit_rune::rune::Pixels::from_rgba(64, 32, vec![200; 64 * 32 * 4]);
    std::fs::create_dir(dir.0.join("0-sub")).unwrap();
    std::fs::write(dir.0.join("1-foto.png"), pixels.to_png().unwrap()).unwrap();
    std::fs::write(dir.0.join("2-nota.txt"), "linha da nota").unwrap();
    dir
}

#[test]
fn o_painel_segue_a_selecao_e_mostra_a_previa() {
    let dir = sample("detalhes");
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    assert!(rt.find("details").is_some(), "o painel abre com a janela");
    assert!(rt.find("details-properties").is_none(), "nada selecionado");

    press(&mut rt, Key::Home, Mods::NONE);
    assert!(rt.find("details-open").is_some());
    assert!(rt.state.details.preview.is_none(), "pasta não tem prévia");

    press(&mut rt, Key::Down, Mods::NONE);
    wait(&mut rt, "a imagem", preview_ready);
    assert!(rt.find("details-image").is_some());

    press(&mut rt, Key::Down, Mods::NONE);
    wait(&mut rt, "o texto", preview_ready);
    assert!(rt.find("details-text").is_some());
    assert!(rt.find("details-image").is_none(), "a anterior saiu");

    rt.update(|s, _| s.select_all());
    settle(&mut rt);
    rt.click("details-properties");
    assert!(
        rt.find("details-open").is_none(),
        "vários não abrem por aqui"
    );
}

#[test]
fn sem_o_painel_na_tela_nenhum_arquivo_e_lido() {
    let dir = sample("detalhes-fechado");
    for (width, open_panel) in [(1200.0, false), (900.0, true)] {
        let mut rt = open(&dir.0, (width, 700.0), true);
        rt.update(|s, _| s.ctrl.state.settings.show_details_panel = open_panel);
        press(&mut rt, Key::End, Mods::NONE);
        rt.update(|s, tx| {
            s.poll_details(tx);
        });
        assert!(rt.find("details").is_none());
        assert!(rt.state.details.preview.is_none());
    }
}

/// Um download na pasta aberta faz a lista ser relida a cada 2 segundos.
#[test]
fn reler_a_pasta_mantem_a_imagem_na_tela() {
    let dir = sample("detalhes-releitura");
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    press(&mut rt, Key::Home, Mods::NONE);
    press(&mut rt, Key::Down, Mods::NONE);
    wait(&mut rt, "a imagem", preview_ready);

    std::fs::write(dir.0.join("3-novo.part"), "um pedaço").unwrap();
    rt.update(|s, _| s.reload_keep_selection());
    assert!(rt.state.ctrl.state.is_loading);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("details-image").is_some(), "durante a leitura");
    settle(&mut rt);
    assert_eq!(rt.state.ctrl.state.all_items.len(), 4);
    assert!(preview_ready(&rt.state), "não foi lida de novo");
    assert!(rt.find("details-image").is_some());

    // Em outra pasta a prévia sai na hora, sem esperar a leitura.
    rt.update(|s, _| {
        s.navigate(dir.0.join("0-sub"));
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.details.preview.is_none());
}

#[test]
fn acessibilidade_do_painel() {
    let dir = sample("detalhes-leitor");
    for dark in [true, false] {
        let mut rt = open(&dir.0, (1200.0, 800.0), dark);
        audit(&mut rt, "pasta atual");
        press(&mut rt, Key::Home, Mods::NONE);
        press(&mut rt, Key::Down, Mods::NONE);
        wait(&mut rt, "a imagem", preview_ready);
        audit(&mut rt, "imagem");
        press(&mut rt, Key::Down, Mods::NONE);
        wait(&mut rt, "o texto", preview_ready);
        audit(&mut rt, "texto");
        rt.update(|s, _| s.select_all());
        audit(&mut rt, "vários itens");
    }
}
