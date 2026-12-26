use kit_rune::rune::{A11yAuditOptions, Key, Mods, Runtime};

use super::dialogs::PasswordError;
use super::*;
use crate::gui::app::tests::{Folder, open, press};
use crate::gui::properties::tests::wait;

/// O que o Samba responderia numa pasta já compartilhada.
fn shared() -> Snapshot {
    Snapshot {
        share: Ok(Some(UserShare {
            name: "teste".into(),
            path: "teste".into(),
            comment: String::new(),
            guest_ok: false,
            acl: vec![
                ("Pessoa".into(), ShareAccess::Full),
                ("Everyone".into(), ShareAccess::Read),
            ],
        })),
        me: "pessoa".into(),
        users: vec!["pessoa".into(), "terceiro".into()],
        issues: vec![],
        setup: vec![],
    }
}

fn not_shared() -> Snapshot {
    Snapshot {
        share: Ok(None),
        ..shared()
    }
}

#[test]
fn compara_permissoes_sem_depender_da_ordem() {
    let mut form = ShareForm::default();
    form.set_snapshot(shared());
    assert!(!form.dirty());
    form.rows[1].selected = ShareAccess::Deny;
    assert!(form.dirty());
    form.rows[1].selected = ShareAccess::None;
    assert!(form.dirty());
    form.rows[1].selected = ShareAccess::Full;
    assert!(!form.dirty());
    form.rows[2].selected = ShareAccess::Deny;
    assert!(form.dirty());
    assert_eq!(form.wanted().acl.len(), 3);
}

/// A janela de propriedades de `folder` na aba Compartilhar, com a resposta `snapshot`.
fn open_tab(folder: &Path, snapshot: Snapshot, dark: bool) -> Runtime<GtApp> {
    let mut rt = open(folder, (1200.0, 800.0), dark);
    rt.update(|s, _| s.open_properties(Vec::new()));
    wait(&mut rt);
    rt.click_by_role("tab", t!("Compartilhar", "Share"));
    assert_eq!(busy(&mut rt), "Lendo compartilhamento…");
    answer(&mut rt, Task::Loaded(Box::new(snapshot)));
    rt
}

fn form(rt: &mut Runtime<GtApp>) -> &mut ShareForm {
    rt.state
        .properties
        .share_form(0)
        .expect("a aba está aberta")
}

/// O que o formulário está fazendo; vazio quando nada.
fn busy(rt: &mut Runtime<GtApp>) -> &'static str {
    form(rt).busy.as_ref().map_or("", |(_, label)| label)
}

/// Responde à tarefa em andamento no lugar do sistema.
fn answer(rt: &mut Runtime<GtApp>, task: Task) {
    rt.update(|s, _| {
        let form = s.properties.share_form(0).expect("a aba está aberta");
        let (request, _) = form.busy.as_mut().expect("nada em andamento");
        *request = Request::Done(Ok(task));
    });
    rt.frame(1.0 / 60.0);
    rt.settle_all();
}

#[test]
fn aplicar_prepara_o_computador_antes_de_compartilhar() {
    let dir = Folder::new("compartilhar");
    let missing = Snapshot {
        setup: vec!["instalar o Samba".into()],
        ..not_shared()
    };
    let mut rt = open_tab(&dir.0, missing, true);
    let name = dir.0.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(form(&mut rt).share_name(), name);
    // Sem nada para aplicar o botão não faz nada.
    rt.click("share-apply");
    assert_eq!(busy(&mut rt), "");

    rt.click("share-enabled");
    rt.click("share-apply");
    let preparing = "Preparando o compartilhamento neste computador…";
    assert_eq!(busy(&mut rt), preparing);
    let done = |remaining| Task::Setup {
        remaining,
        apply_after: true,
    };
    answer(&mut rt, done(vec!["entrar de novo na sessão".into()]));
    assert_eq!(busy(&mut rt), "");
    let error = form(&mut rt).error.take().unwrap();
    assert!(error.contains("entrar de novo na sessão"));

    rt.click("share-apply");
    answer(&mut rt, done(Vec::new()));
    assert_eq!(busy(&mut rt), "Aplicando alterações…");
    answer(&mut rt, Task::Applied);
    assert!(form(&mut rt).notice.as_ref().unwrap().contains(&name));
    assert_eq!(busy(&mut rt), "Lendo compartilhamento…");
}

#[test]
fn nome_invalido_nao_aplica_e_o_acesso_e_escolhido_na_lista() {
    let dir = Folder::new("compartilhar-nome");
    let mut rt = open_tab(&dir.0, shared(), false);
    rt.click("share-name");
    press(&mut rt, Key::Text("*".into()), Mods::NONE);
    rt.frame(1.0 / 60.0);
    rt.click("share-apply");
    assert_eq!(busy(&mut rt), "");
    rt.click("share-name");
    press(&mut rt, Key::End, Mods::NONE);
    press(&mut rt, Key::Backspace, Mods::NONE);
    assert!(!form(&mut rt).dirty());
    // Esc sai do campo sem fechar a janela.
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.presented_focus_key(), Some("props-0-dialog"));

    rt.click_by_role("combobox", "Acesso de terceiro");
    rt.click_by_role("option", "Negado");
    let form = form(&mut rt);
    assert_eq!(form.picking, None);
    assert!(form.rows[2].selected == ShareAccess::Deny && form.dirty());
    rt.click("share-apply");
    assert_eq!(busy(&mut rt), "Aplicando alterações…");
}

#[test]
fn senha_e_conferida_e_apagada_depois_de_usada() {
    let dir = Folder::new("compartilhar-senha");
    let mut rt = open_tab(&dir.0, shared(), true);
    let typed = |rt: &mut Runtime<GtApp>| {
        let Sheet::Password(form) = &form(rt).sheet else {
            panic!("o diálogo de senha fechou");
        };
        let (password, confirm) = (&form.password.text, &form.confirm.text);
        (
            password.to_string(),
            confirm.to_string(),
            form.error.clone(),
        )
    };
    rt.click("share-password-open");
    rt.frame(1.0 / 60.0);
    // Um clique fora não joga fora o que se digitou.
    rt.pointer_move(5.0, 5.0);
    rt.pointer_down(5.0, 5.0);
    rt.pointer_up(5.0, 5.0);
    rt.frame(1.0 / 60.0);
    for key in ["share-password", "share-password-confirm"] {
        let key = format!("/{key}/");
        let shown = rt.elements().into_iter().filter(|e| e.path.contains(&key));
        let masked = shown.filter(|e| rt.element_is_secure(&e.path)).count();
        assert_ne!(masked, 0, "{key} mostra o que se digita");
    }
    rt.click("share-confirm");
    assert_eq!(typed(&mut rt).2, Some(PasswordError::Empty));

    rt.click(dialogs::PASSWORD);
    press(&mut rt, Key::Text("abc".into()), Mods::NONE);
    press(&mut rt, Key::Tab, Mods::NONE);
    press(&mut rt, Key::Text("ab".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(typed(&mut rt).2, Some(PasswordError::Mismatch));
    assert_eq!(busy(&mut rt), "");

    press(&mut rt, Key::Text("c".into()), Mods::NONE);
    press(&mut rt, Key::Enter, Mods::NONE);
    assert_eq!(busy(&mut rt), "Definindo a senha do Samba…");
    answer(&mut rt, Task::Password(Err("recusada".into())));
    let refused = Some(PasswordError::Refused("recusada".into()));
    assert_eq!(typed(&mut rt), (String::new(), String::new(), refused));

    // Fechar o diálogo devolve o teclado à janela, e só o Esc seguinte a fecha.
    press(&mut rt, Key::Escape, Mods::NONE);
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert!(matches!(form(&mut rt).sheet, Sheet::None));
    press(&mut rt, Key::Escape, Mods::NONE);
    assert!(rt.state.properties.share_form(0).is_none());
}

#[test]
fn aba_e_dialogos_sao_acessiveis_nos_dois_temas() {
    for dark in [true, false] {
        let dir = Folder::new("compartilhar-a11y");
        let mut rt = open_tab(&dir.0, shared(), dark);
        let audit = |rt: &mut Runtime<GtApp>, place: &str| {
            rt.frame(1.0 / 60.0);
            rt.settle_all();
            let options = A11yAuditOptions::new().with_contrast(true);
            let issues = rt.a11y_audit_with(&options);
            assert!(issues.is_empty(), "{place}, escuro: {dark}\n{issues:#?}");
        };
        audit(&mut rt, "aba");
        form(&mut rt).setup = vec!["instalar o Samba".into()];
        form(&mut rt).error = Some("falhou".into());
        form(&mut rt).notice = Some("pronto".into());
        form(&mut rt).name = TextEdit::new("");
        audit(&mut rt, "avisos");
        let mut password = dialogs::PasswordForm::new("pessoa".into());
        password.error = Some(PasswordError::Mismatch);
        for (place, sheet) in [
            ("senha", Sheet::Password(Box::new(password))),
            (
                "endereços",
                Sheet::Addresses(vec![("SMB".into(), "smb://pc.local/teste".into())]),
            ),
            (
                "status",
                Sheet::Status {
                    rows: vec![
                        ("Serviço".into(), "ativo".into(), true),
                        ("Firewall".into(), "bloqueia o Samba".into(), false),
                    ],
                    connections: Some(Ok(String::new())),
                },
            ),
        ] {
            rt.update(|s, _| s.properties.share_form(0).unwrap().sheet = sheet);
            audit(&mut rt, place);
        }
    }
}
