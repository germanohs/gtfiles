use super::*;
use crate::app::state::Transfer;
use crate::gui::app::tests::{Folder, command, open, press, settle};
use crate::gui::details::tests::audit;
use db::{Context, Kind, Outcome};
use kit_rune::rune::{Key, Mods, Runtime};
use std::path::Path;

fn attach(rt: &mut Runtime<GtApp>, folder: &Path) {
    rt.update(|s, _| {
        s.ctrl
            .start_history(folder.join("state/log.sqlite3"))
            .unwrap()
    });
}

fn wait(rt: &mut Runtime<GtApp>, check: impl Fn(&HistoryView) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        rt.frame(1. / 60.);
        let view = &rt.state.history_view;
        assert!(view.save_error.is_none(), "{:?}", view.save_error);
        if !view.pending && !view.refresh && !view.deleting && check(view) {
            rt.settle_all();
            rt.frame(1. / 60.);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "esperando o histórico, erro {:?}, total {:?}",
            view.error,
            view.list.as_ref().map(|p| p.total)
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn count(rt: &mut Runtime<GtApp>, n: usize) {
    wait(rt, |view| view.list.as_ref().is_some_and(|p| p.total == n));
}

fn shortcut(rt: &mut Runtime<GtApp>) {
    press(
        rt,
        Key::Command('H'),
        Mods {
            cmd: true,
            ctrl: true,
            shift: true,
            ..Mods::NONE
        },
    );
    assert!(rt.state.history_view.visible && rt.state.page == Shown::Operations);
}

#[test]
fn copiar_reabrir_buscar_ver_detalhes_e_apagar_o_registro_sem_tocar_nos_arquivos() {
    let folder = Folder::new("hist-janela");
    let source = folder.0.join("Orçamento março.ods");
    let target = folder.0.join("Disco de teste");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(&source, b"conteudo de teste").unwrap();
    let saved = target.join(source.file_name().unwrap());
    let mut rt = open(&folder.0, (1200., 760.), true);
    attach(&mut rt, &folder.0);
    rt.update(|s, _| s.transfer(vec![source.clone()], target.clone(), Transfer::Copy, false));
    settle(&mut rt);
    assert_eq!(std::fs::read(&saved).unwrap(), b"conteudo de teste");
    rt.click("operations-toggle");
    rt.click("clear-operations");
    assert!(rt.state.ctrl.state.operations.is_empty());
    drop(rt);
    let mut rt = open(&folder.0, (1200., 760.), true);
    attach(&mut rt, &folder.0);
    let clip = kit_rune::rune::clipboard::memory();
    rt.use_clipboard(&clip);
    shortcut(&mut rt);
    count(&mut rt, 1);
    let op = &rt.state.history_view.list.as_ref().unwrap().items[0];
    assert_eq!(op.kind, Kind::Copy);
    assert_eq!(op.outcome, Outcome::Completed);
    assert_eq!(op.bytes, Some(17));
    assert_eq!(op.files, Some(1));
    command(&mut rt, 'f');
    press(&mut rt, Key::Text("orcamento disco".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    count(&mut rt, 1);
    assert_eq!(rt.state.history_view.form.search.text, "orcamento disco");
    rt.click("history-open-1");
    wait(&mut rt, |v| v.lines.is_some());
    rt.click("history-copy");
    let copied = clip.text().unwrap();
    assert!(copied.contains(source.to_str().unwrap()));
    assert!(copied.contains(saved.to_str().unwrap()));
    assert!(!copied.contains("conteudo de teste"));
    rt.click("history-remove");
    assert!(matches!(
        rt.state.modal,
        Some(Modal::EraseHistory(Erase::One(1)))
    ));
    rt.settle_all();
    rt.click("dismiss");
    rt.settle_all();
    assert!(rt.find("history-remove").is_some());
    rt.click("history-remove");
    rt.settle_all();
    rt.click("confirm");
    count(&mut rt, 0);
    assert_eq!(
        std::fs::read(&saved).unwrap(),
        std::fs::read(&source).unwrap()
    );
}

#[test]
fn operacoes_de_edicao_desfazer_pausa_e_limpeza_do_perfil() {
    let folder = Folder::new("hist-editar");
    let mut rt = open(&folder.0, (1150., 740.), true);
    attach(&mut rt, &folder.0);
    rt.click("new-folder");
    press(&mut rt, Key::Text("Pasta de teste".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    let original = folder.0.join("Pasta de teste");
    assert!(original.is_dir());
    press(&mut rt, Key::Function(2), Mods::NONE);
    press(&mut rt, Key::Text("Renomeada".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    settle(&mut rt);
    assert!(folder.0.join("Renomeada").is_dir());
    command(&mut rt, 'z');
    settle(&mut rt);
    assert!(original.is_dir());
    rt.click(t!("Operações", "Operations"));
    rt.click("history-tab");
    count(&mut rt, 3);
    let ops = &rt.state.history_view.list.as_ref().unwrap().items;
    assert_eq!(ops[0].context, Context::Undo);
    assert_eq!(ops[0].target.as_deref(), original.to_str());
    assert_eq!(ops[1].kind, Kind::Rename);
    assert_eq!(ops[2].kind, Kind::Folder);
    rt.click("record-history");
    assert!(!rt.state.ctrl.state.settings.record_history);
    rt.update(|s, _| {
        s.ctrl.start_duplicate(vec![original.clone()]).unwrap();
    });
    settle(&mut rt);
    assert!(folder.0.join("Pasta de teste (2)").is_dir());
    rt.click("history-refresh");
    count(&mut rt, 3);
    rt.click("history-clear");
    rt.settle_all();
    rt.click("confirm");
    count(&mut rt, 0);
    assert!(original.is_dir());
    assert!(!rt.state.ctrl.state.operations.is_empty());
}

#[test]
fn filtros_combinados_validacao_paginacao_e_consultas_atrasadas() {
    let folder = Folder::new("hist-filtros");
    let mut rt = open(&folder.0, (1200., 850.), false);
    attach(&mut rt, &folder.0);
    for i in 0..29 {
        let (kind, error) = if i == 5 {
            (Kind::Delete, Some("Permissão negada"))
        } else {
            (Kind::Copy, None)
        };
        rt.state
            .ctrl
            .history
            .as_ref()
            .unwrap()
            .ticket(kind)
            .finish_simple(
                vec![format!("/tmp/Férias {i}.txt").into()],
                None,
                error,
                false,
            );
    }
    shortcut(&mut rt);
    count(&mut rt, 29);
    rt.click("history-next");
    wait(&mut rt, |v| v.list.as_ref().unwrap().number == 1);
    assert!(rt.find("history-open-1").is_some());
    rt.click("history-prev");
    wait(&mut rt, |v| v.list.as_ref().unwrap().number == 0);
    rt.click("history-filters");
    rt.settle_all();
    for (key, label) in [
        ("history-kind-trigger", t!("Exclusão", "Deletion")),
        ("history-outcome-trigger", t!("Com erros", "With errors")),
    ] {
        rt.click(key);
        rt.frame(1. / 60.);
        rt.click_by_role("option", label);
        count(&mut rt, 1);
    }
    rt.click("history-from");
    press(&mut rt, Key::Text("31/02/2026".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    wait(&mut rt, |v| v.error.is_some());
    assert!(rt.find("history-open-6").is_none());
    rt.click("history-reset");
    count(&mut rt, 29);
    rt.click("history-query");
    press(&mut rt, Key::Text("ferias permissao".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    count(&mut rt, 1);
    assert!(rt.find("history-open-6").is_some());
    let view = &mut rt.state.history_view;
    view.apply(Reply::List(view.version - 1, Err("consulta antiga".into())));
    assert!(view.error.is_none());
}

#[test]
fn historico_e_filtros_sao_acessiveis_nos_dois_temas_e_na_janela_minima() {
    for (i, (size, dark)) in [
        ((480., 420.), false),
        ((500., 720.), true),
        ((800., 620.), false),
        ((1200., 760.), true),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = Folder::new(&format!("hist-a11y-{i}"));
        let mut rt = open(&folder.0, size, dark);
        attach(&mut rt, &folder.0);
        let h = rt.state.ctrl.history.as_ref().unwrap();
        h.ticket(Kind::Extract).finish_simple(
            vec![format!("/home/{}.zip", "sem espaços".repeat(40)).into()],
            Some("/home/arquivos".into()),
            Some("arquivo incompleto"),
            false,
        );
        shortcut(&mut rt);
        count(&mut rt, 1);
        audit(&mut rt, "histórico");
        for key in [
            "session-tab",
            "history-tab",
            "record-history",
            "history-refresh",
            "history-clear",
            "history-query",
            "history-filters",
            "history-open-1",
        ] {
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap()
                .rect;
            assert!(
                x >= 0. && x + w <= size.0 + 1. && y + h <= size.1 + 1.,
                "{key} em {size:?}, {x} {y} {w} {h}"
            );
        }
        rt.click("history-open-1");
        wait(&mut rt, |v| v.lines.is_some());
        audit(&mut rt, "detalhes");
        rt.click("history-back");
        count(&mut rt, 1);
        rt.click("history-filters");
        audit(&mut rt, "filtros");
        rt.click("history-clear");
        audit(&mut rt, "confirmação");
        rt.click("dismiss");
    }
}

#[test]
fn detalhe_encontra_item_no_fim_de_um_lote_e_preserva_busca_ao_voltar() {
    let dir = Folder::new("hist-muitos-itens");
    let mut rt = open(&dir.0, (800., 620.), true);
    attach(&mut rt, &dir.0);
    let history = rt.state.ctrl.history.as_ref().unwrap();
    history.ticket(Kind::Delete).finish_simple(
        (0..1000)
            .map(|i| format!("/exemplo/Edição-{i:03}.csv").into())
            .collect(),
        None,
        None,
        false,
    );
    shortcut(&mut rt);
    count(&mut rt, 1);
    rt.click("history-query");
    press(&mut rt, Key::Text("edicao-999".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    count(&mut rt, 1);
    rt.click("history-open-1");
    wait(&mut rt, |v| v.lines.as_ref().is_some_and(|p| p.total == 1));
    let item = &rt.state.history_view.lines.as_ref().unwrap().items[0];
    assert_eq!(item.value, "/exemplo/Edição-999.csv");
    command(&mut rt, 'f');
    rt.frame(1. / 60.);
    press(&mut rt, Key::Text("edicao-025".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    wait(&mut rt, |v| v.lines.as_ref().is_some_and(|p| p.total == 1));
    assert!(rt.state.history_view.selected.is_some());
    assert_eq!(
        rt.state.history_view.lines.as_ref().unwrap().items[0].value,
        "/exemplo/Edição-025.csv"
    );
    rt.click("history-clear-query");
    wait(&mut rt, |v| {
        v.lines.as_ref().is_some_and(|p| p.total == 1000)
    });
    rt.click("history-next");
    wait(&mut rt, |v| v.lines.as_ref().is_some_and(|p| p.number == 1));
    assert_eq!(
        rt.state.history_view.lines.as_ref().unwrap().items[0].value,
        "/exemplo/Edição-025.csv"
    );
    rt.click("history-back");
    count(&mut rt, 1);
    assert_eq!(rt.state.history_view.form.search.text, "edicao-999");
}
