//! Testes da galeria, sem abrir janela: clicam e digitam como uma pessoa e conferem o estado.

use kit_rune::rune::{A11yAuditOptions, Env, Key, KeyEvent, Runtime};

use super::*;

fn open(dark: bool, width: f32) -> Runtime<Gallery> {
    let mut rt = gallery(Gallery::default()).headless_runtime(
        (width, 800.0),
        Env {
            system_dark: dark,
            scale: 1.0,
        },
    );
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<Gallery>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn write(rt: &mut Runtime<Gallery>, field: &str, words: &str) {
    rt.click(field);
    for c in words.chars() {
        press(rt, Key::Text(c.into()));
    }
}

/// O nome de quem está com o foco do teclado.
fn focused(rt: &Runtime<Gallery>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)?
        .accessible_name
}

fn wait(rt: &mut Runtime<Gallery>, seconds: usize) {
    for _ in 0..seconds * 60 {
        rt.frame(1.0 / 60.0);
    }
}

/// Nome acessível, alvo de clique, papel do foco e contraste de cada página, nos dois temas e com
/// o menu largo e estreito.
#[test]
fn every_page_passes_the_accessibility_audit() {
    let mut problems = Vec::new();
    for (dark, width) in [(false, 1200.0), (true, 1200.0), (true, 500.0)] {
        let mut rt = open(dark, width);
        let mut check = |rt: &mut Runtime<Gallery>, place: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
            problems.extend(
                issues
                    .into_iter()
                    .map(|issue| format!("{place}, tema escuro={dark}, {width} px: {issue:?}")),
            );
        };
        for page in [
            "Visão geral",
            "Processos",
            "Nova tarefa",
            "Componentes",
            "Configurações",
        ] {
            rt.click(page);
            check(&mut rt, page);
        }
        rt.click("Nova tarefa");
        rt.click("save");
        check(&mut rt, "formulário com erros");
        rt.click("Visão geral");
        if rt.find("nav-toggle").is_some() {
            rt.click("nav-toggle");
            check(&mut rt, "menu recolhido");
        }
        rt.click("new-alert");
        check(&mut rt, "diálogo");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn search_sort_and_stop_a_process() {
    let mut rt = open(true, 1200.0);
    rt.click("Processos");
    write(&mut rt, "search", "firefox");
    assert_eq!(rt.state.processes.rows.len(), 1667);
    rt.click_by_role("columnheader", "CPU");
    let cpu: Vec<f32> = rt
        .state
        .processes
        .rows
        .iter()
        .map(|&i| rt.state.processes.all[i].cpu)
        .collect();
    assert!(
        cpu.is_sorted() || cpu.iter().rev().is_sorted(),
        "a coluna clicada ordena a lista"
    );

    let pid = rt.state.processes.all[rt.state.processes.rows[0]]
        .pid
        .clone();
    let row = format!("rows/{pid}");
    for (answer, left) in [("keep", 20_000), ("confirm-stop", 19_999)] {
        rt.click(&row);
        rt.click("stop");
        rt.click(answer);
        assert_eq!(rt.state.processes.all.len(), left, "{answer}");
    }
    assert!(rt.state.processes.all.iter().all(|p| p.pid != pid));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        focused(&rt).as_deref(),
        Some("Processos"),
        "o botão ficou desativado: o foco volta para a tabela"
    );

    write(&mut rt, "search", "zzz");
    rt.click("clear");
    assert_eq!(
        rt.state.processes.rows.len(),
        19_999,
        "limpar traz todos de volta"
    );
}

#[test]
fn form_explains_each_error_and_saves() {
    let mut rt = open(false, 1200.0);
    rt.click("Nova tarefa");
    rt.click("save");
    assert!(
        rt.state.form.tried
            && rt.state.form.name_error().is_some()
            && rt.state.form.email_error().is_some()
    );
    // O foco foi para o primeiro campo com erro, então dá para digitar direto.
    "Fotos"
        .chars()
        .for_each(|c| press(&mut rt, Key::Text(c.into())));
    assert_eq!(
        (rt.state.form.name.text.as_str(), rt.state.form.name_error()),
        ("Fotos", None)
    );
    write(&mut rt, "task-email", "ana@exemplo.com");
    assert_eq!(rt.state.form.email_error(), None);
    press(&mut rt, Key::Enter);
    assert!(
        !rt.state.form.tried && rt.state.form.name.text.is_empty(),
        "salvar limpa o formulário"
    );
    assert!(rt.find("aviso-1").is_some(), "e avisa");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        focused(&rt).as_deref(),
        Some("Nome da tarefa"),
        "e o foco volta ao primeiro campo"
    );
}

#[test]
fn alert_dialog_closes_and_creates() {
    let mut rt = open(true, 1200.0);
    rt.click("new-alert");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.alert_open, "Esc fecha");
    rt.click("new-alert");
    rt.click("create");
    assert!(
        rt.state.alert_open && rt.state.alert_tried,
        "sem nome, o diálogo fica e mostra o erro"
    );
    write(&mut rt, "alert-name", "Disco cheio");
    rt.click("create");
    assert!(!rt.state.alert_open);
    assert_eq!(rt.state.alerts[0].text, "Disco cheio");
}

#[test]
fn notices_leave_by_themselves_except_errors() {
    let mut rt = open(false, 1200.0);
    rt.click("Componentes");
    rt.click("ok");
    rt.click("fail");
    assert!(rt.find("aviso-1").is_some() && rt.find("aviso-2").is_some());
    wait(&mut rt, 6);
    assert!(rt.find("aviso-1").is_none(), "o de sucesso some em 5 s");
    assert!(rt.find("aviso-2").is_some(), "o de erro espera a pessoa");
    rt.click_by_role("button", "Fechar");
    wait(&mut rt, 1);
    assert!(rt.find("aviso-2").is_none());
}

#[test]
fn menu_collapses_and_opens_with_the_keyboard() {
    let mut rt = open(false, 1200.0);
    // Um rótulo que está sumindo ainda aparece na lista por alguns quadros.
    let labels = |rt: &Runtime<Gallery>| {
        let shown = rt.elements().into_iter().filter(|e| !e.exiting);
        shown
            .filter(|e| e.text.as_deref() == Some("Nova tarefa"))
            .count()
    };
    assert_eq!(labels(&rt), 1);
    press(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("Recolher menu"));
    press(&mut rt, Key::Enter);
    assert_eq!(labels(&rt), 0, "recolhido, só os ícones");
    assert_eq!(focused(&rt).as_deref(), Some("Expandir menu"));
    press(&mut rt, Key::Enter);
    assert_eq!(labels(&rt), 1);
    assert_eq!(focused(&rt).as_deref(), Some("Recolher menu"));

    // O clique recolhe o menu sem capturar o próximo Enter da página.
    let mut pointer = open(false, 1200.0);
    pointer.click("nav-toggle");
    pointer.frame(1.0 / 60.0);
    assert_eq!(labels(&pointer), 0);
    assert_eq!(focused(&pointer), None);
    press(&mut pointer, Key::Enter);
    assert_eq!(labels(&pointer), 0);

    let narrow = open(false, 800.0);
    assert!(
        narrow.find("nav-toggle").is_none(),
        "em janela estreita só cabem os ícones"
    );
}

#[test]
fn theme_follows_the_system_until_someone_picks() {
    let mut rt = open(true, 1200.0);
    assert!(rt.state.ui.kit().dark);
    rt.click("Configurações");
    rt.click_by_role("radio", "Claro");
    assert!(!rt.state.ui.kit().dark);
    rt.click_by_role("radio", "Sistema");
    assert!(rt.state.ui.kit().dark);
}
