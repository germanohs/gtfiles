use std::time::Duration;

use kit_rune::rune::{A11yAuditOptions, Runtime};

use super::*;
use crate::core::operation_progress::CancelToken;
use crate::core::settings::OperationProfile;
use crate::gui::app::tests::{Folder, open};
use crate::gui::pages;

fn task(id: u64, kind: OperationKind, is_running: bool) -> OperationTask {
    OperationTask {
        id,
        kind,
        summary: format!("Operação {id}"),
        profile: OperationProfile {
            scanners: 4,
            workers: 8,
            refresh_interval_seconds: 1,
        },
        cancel: Some(CancelToken::new()),
        finished_at: None,
        progress: None,
        simple_percent: None,
        status_text: String::new(),
        is_running,
        cancelled: false,
        error_count: 0,
        error_samples: Vec::new(),
    }
}

/// Uma cópia pela metade, um 7-Zip sem porcentagem, uma pronta, uma cancelada e uma com erros.
fn tasks() -> Vec<OperationTask> {
    let progress = OperationProgress {
        phase: OperationPhase::Copying,
        copy_workers: Some(3),
        total_files: 1200,
        completed_files: 300,
        total_bytes: 4 << 30,
        completed_bytes: 1 << 30,
        bytes_per_second: 512.0 * 1024.0 * 1024.0,
        files_per_second: 140.0,
        elapsed: Duration::from_secs(2),
        current_file: format!("/origem/{}/arquivo.bin", "pasta comprida ".repeat(12)),
        ..Default::default()
    };
    let mut copy = task(1, OperationKind::Copy, true);
    copy.summary = format!("Copiando para {}", "/destino/de/nome/comprido".repeat(6));
    copy.progress = Some(progress.clone());
    let mut zip = task(2, OperationKind::ArchiveCompress, true);
    zip.cancel = None;
    let mut done = task(3, OperationKind::Move, false);
    done.status_text = "3 itens movidos".into();
    done.progress = Some(OperationProgress {
        phase: OperationPhase::Completed,
        completed_files: 1200,
        completed_bytes: 4 << 30,
        copy_workers: None,
        ..progress
    });
    let mut cancelled = task(4, OperationKind::Delete, false);
    cancelled.cancelled = true;
    let mut failed = task(5, OperationKind::ArchiveExtract, false);
    failed.error_count = 3;
    failed.error_samples = vec!["a.txt: sem permissão".into(), "b.txt: disco cheio".into()];
    vec![copy, zip, done, cancelled, failed]
}

fn open_operations(folder: &Folder, width: f32, dark: bool) -> Runtime<GtApp> {
    let mut rt = open(&folder.0, (width, 800.0), dark);
    rt.update(|s, _| {
        s.page = pages::Page::Operations;
        s.ctrl.state.operations = tasks();
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    rt
}

fn ids(rt: &Runtime<GtApp>) -> Vec<u64> {
    let ops = &rt.state.ctrl.state.operations;
    ops.iter().map(|task| task.id).collect()
}

#[test]
fn the_menu_counts_the_running_operations() {
    let folder = Folder::new("operacoes-menu");
    let mut rt = open_operations(&folder, 1200.0, true);
    let label = |rt: &Runtime<GtApp>| {
        let key = Some(t!("Operações", "Operations"));
        let mut items = rt.elements().into_iter();
        let item = items.find(|e| e.role == "link" && e.key.as_deref() == key);
        item.unwrap().accessible_name.unwrap()
    };
    assert!(label(&rt).ends_with(" (2)"), "{}", label(&rt));
    rt.update(|s, _| s.ctrl.state.operations.retain(|task| !task.is_running));
    rt.frame(1.0 / 60.0);
    assert_eq!(label(&rt), t!("Operações", "Operations"));
}

#[test]
fn cards_cancel_show_errors_and_leave_the_list() {
    let folder = Folder::new("operacoes");
    let mut rt = open_operations(&folder, 1200.0, true);
    let place = |id: u64| rt.find(&format!("op-{id}")).unwrap().1;
    assert!(place(5) < place(1), "a mais nova em cima");
    assert!(
        rt.find("cancel-2").is_none(),
        "a que não aceita cancelamento não tem o botão"
    );
    assert!(rt.find("dismiss-1").is_none());

    rt.click("cancel-1");
    assert!(rt.state.ctrl.state.operations[0].is_cancelling());

    rt.click("errors-5");
    let Some(Modal::Message { title, body, error }) = &rt.state.modal else {
        panic!("os detalhes não abriram");
    };
    assert!(*error && title.ends_with("Operação 5"));
    assert!(body.starts_with("a.txt: sem permissão\nb.txt: disco cheio\n"));
    assert!(body.ends_with(t!("… e mais 1", "… and 1 more")), "{body}");
    rt.update(|s, _| s.close_modal());
    rt.settle_all();

    rt.click("dismiss-4");
    assert_eq!(ids(&rt), [1, 2, 3, 5]);
    rt.click("clear-operations");
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    assert_eq!(ids(&rt), [1, 2], "as que estão rodando ficam");
    assert!(rt.find("clear-operations").is_none());
}

#[test]
fn phase_and_fraction_follow_the_operation() {
    let [copy, zip, done, ..] = &tasks()[..] else {
        unreachable!()
    };
    assert_eq!(progress_fraction(copy), Some(0.25));
    assert_eq!(phase_text(copy), t!("Copiando", "Copying"));
    assert_eq!(progress_fraction(zip), None, "sem porcentagem ainda");
    assert_eq!(phase_text(zip), t!("Iniciando…", "Starting…"));
    assert_eq!(progress_fraction(done), Some(1.0));
    assert_eq!(phase_text(done), "3 itens movidos");

    let mut last_block = copy.clone();
    let progress = last_block.progress.as_mut().unwrap();
    progress.in_flight_bytes = progress.total_bytes - progress.completed_bytes;
    assert_eq!(
        phase_text(&last_block),
        t!("Finalizando a gravação…", "Finishing writes…")
    );
    let mut half = zip.clone();
    half.simple_percent = Some(50);
    assert_eq!(progress_fraction(&half), Some(0.5));
}

#[test]
fn the_operations_page_passes_the_accessibility_audit() {
    let folder = Folder::new("operacoes-auditoria");
    let mut problems = Vec::new();
    for (dark, width) in [
        (false, 1200.0),
        (true, 1200.0),
        (false, 500.0),
        (true, 800.0),
    ] {
        let mut rt = open_operations(&folder, width, dark);
        let mut check = |rt: &mut Runtime<GtApp>, place: &str| {
            rt.settle_all();
            rt.frame(1.0 / 60.0);
            for issue in rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true)) {
                problems.push(format!("{place}, escuro={dark}, {width} px: {issue:?}"));
            }
        };
        check(&mut rt, "página");
        rt.update(|s, _| s.ctrl.state.operations.clear());
        check(&mut rt, "página vazia");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn permissoes_contam_arquivos_e_pastas_e_podem_ser_canceladas_no_painel() {
    let folder = Folder::new("operacoes-permissoes");
    let mut rt = open(&folder.0, (500.0, 720.0), true);
    let mut permissions = task(6, OperationKind::Permissions, true);
    let cancel = permissions.cancel.clone().unwrap();
    permissions.progress = Some(OperationProgress {
        phase: OperationPhase::Scanning,
        total_files: 30,
        total_directories: 10,
        ..Default::default()
    });
    assert_eq!(progress_fraction(&permissions), None);
    assert_eq!(
        phase_text(&permissions),
        t!("Lendo permissões…", "Reading permissions…")
    );
    let progress = permissions.progress.as_mut().unwrap();
    progress.phase = OperationPhase::ChangingPermissions;
    progress.completed_files = 20;
    assert_eq!(
        phase_text(&permissions),
        t!("Alterando permissões…", "Changing permissions…")
    );
    assert_eq!(progress_fraction(&permissions), Some(0.5));
    rt.update(|s, _| {
        s.page = pages::Page::Operations;
        s.ctrl.state.operations = vec![permissions];
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let issues = rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true));
    assert!(issues.is_empty(), "{issues:#?}");
    rt.click("cancel-6");
    assert!(cancel.is_cancelled());
}
