//! Auditoria de acessibilidade da janela principal, dos menus e dos diálogos dela.
use std::path::PathBuf;

use kit_rune::rune::{A11yAuditOptions, PointerPress, Runtime};

use super::{Folder, open, row_of, settle, type_text};
use crate::app::state::{Transfer, TransferConflict};
use crate::gui::app::GtApp;
use crate::gui::desktop::DialogPurpose;
use crate::gui::menus::MenuKind;
use crate::gui::modals::{Modal, PromptKind};

const AT: PointerPress = PointerPress { x: 300.0, y: 200.0 };

/// Nome e o que a pessoa fez até ali.
type Situation = (&'static str, fn(&mut GtApp));

/// Cada situação da janela que precisa passar na auditoria.
fn situations() -> Vec<Situation> {
    vec![
        ("lista", |_| {}),
        ("item escolhido", |s| s.selected = [0].into()),
        ("endereço em edição", |s| s.edit_address()),
        ("menu dos itens", |s| {
            s.selected = [0].into();
            s.open_menu(MenuKind::Items, AT);
        }),
        ("menu da pasta", |s| s.open_menu(MenuKind::Folder, AT)),
        ("menu do endereço", |s| s.open_menu(MenuKind::Address, AT)),
        ("nome novo", |s| s.open_prompt(PromptKind::NewFolder)),
        ("nome recusado", |s| {
            s.reopen_prompt(PromptKind::NewFile, "a/b", "Nome inválido".into())
        }),
        ("senha", |s| {
            s.open_luks_password("/dev/sdz1".into(), "Cofre".into())
        }),
        ("caminho", |s| {
            s.open_path_input(DialogPurpose::CopyTo(Vec::new()), "/tmp".as_ref())
        }),
        ("conflito", |s| {
            s.modal = Some(Modal::CopyConflict(TransferConflict {
                paths: vec![PathBuf::from("/tmp/a.txt")],
                target: "/tmp/b".into(),
                kind: Transfer::Copy,
                as_root: false,
                conflicts: vec!["a.txt".into()],
            }))
        }),
        ("excluir", |s| {
            s.modal = Some(Modal::ConfirmDelete {
                paths: (0..40).map(|i| format!("/tmp/{i}.txt").into()).collect(),
                undo_position: None,
                as_root: false,
            })
        }),
        ("mensagem", |s| {
            s.modal = Some(Modal::Message {
                title: "Falha".into(),
                body: "A pasta não abriu.".into(),
                error: true,
            })
        }),
        ("sair", |s| s.modal = Some(Modal::ConfirmQuit)),
    ]
}

fn problems(rt: &Runtime<GtApp>) -> Vec<String> {
    rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true))
        .into_iter()
        .map(|issue| format!("{issue:?}"))
        .collect()
}

#[test]
fn a_janela_os_menus_e_os_dialogos_passam_na_auditoria() {
    let dir = Folder::new("auditoria");
    dir.folder("Pasta");
    dir.file("a.txt");
    let empty = Folder::new("auditoria-vazia");
    let mut found = Vec::new();
    for (dark, width) in [(false, 1200.0), (true, 800.0), (true, 500.0)] {
        for (name, set) in situations() {
            let mut rt = open(&dir.0, (width, 700.0), dark);
            rt.update(|s, _| set(s));
            settle(&mut rt);
            let place = format!("{name}, escuro={dark}, {width} px");
            found.extend(problems(&rt).iter().map(|p| format!("{place}: {p}")));
        }
        let rt = open(&empty.0, (width, 700.0), dark);
        found.extend(problems(&rt).iter().map(|p| format!("pasta vazia: {p}")));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_senha_digitada_nao_aparece_na_tela() {
    let dir = Folder::new("senha");
    let mut rt = open(&dir.0, (800.0, 600.0), true);
    rt.update(|s, _| s.open_luks_password("/dev/sdz1".into(), "Cofre".into()));
    settle(&mut rt);
    type_text(&mut rt, "segredo");
    assert_eq!(rt.state.modal_text.text, "segredo");
    assert!(!format!("{:?}", rt.elements()).contains("segredo"));
    rt.update(|s, _| s.close_modal());
    assert!(rt.state.modal_text.text.is_empty());
}

#[test]
fn o_botao_direito_escolhe_o_item_e_abre_o_menu_dele() {
    let dir = Folder::new("menu");
    dir.file("a.txt");
    let mut rt = open(&dir.0, (1200.0, 800.0), true);
    let spoken = format!("{:?}", rt.accessibility_tree());
    let row = spoken.find("\"a.txt ").map(|at| &spoken[at + 1..]);
    let row = row.and_then(|rest| rest.split('"').next());
    assert!(row.is_some_and(|row| row.ends_with(" 5 B")), "{row:?}");
    let (x, y) = rt.find(&row_of(&rt, "a.txt")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.selected.len(), 1);
    assert!(rt.state.menu.is_some());
}
