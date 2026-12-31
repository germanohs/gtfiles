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
    assert!(
        place(2) < place(1) && place(1) < place(5) && place(5) < place(4),
        "ativas primeiro, mais novas por grupo"
    );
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

    // Cancelada ou com erros nunca salta para 100%: conserva a fração realmente alcançada.
    let mut cancelled_copy = copy.clone();
    cancelled_copy.is_running = false;
    cancelled_copy.cancelled = true;
    cancelled_copy.progress.as_mut().unwrap().phase = OperationPhase::Cancelled;
    assert_eq!(progress_fraction(&cancelled_copy), Some(0.25));

    let mut failed_copy = copy.clone();
    failed_copy.is_running = false;
    failed_copy.error_count = 2;
    failed_copy.progress.as_mut().unwrap().errors = 2;
    failed_copy.progress.as_mut().unwrap().phase = OperationPhase::Completed;
    assert_eq!(progress_fraction(&failed_copy), Some(0.25));

    // Cancelando exibe estado imediato e Preparing/Syncing usam mensagens claras.
    let mut cancelling = copy.clone();
    cancelling.cancel = Some(CancelToken::new());
    cancelling.cancel.as_ref().unwrap().cancel();
    assert_eq!(phase_text(&cancelling), t!("Cancelando…", "Canceling…"));

    let mut syncing = copy.clone();
    syncing.kind = OperationKind::Move;
    syncing.progress.as_mut().unwrap().phase = OperationPhase::Syncing;
    assert_eq!(
        phase_text(&syncing),
        t!(
            "Movendo: sincronizando gravação no disco…",
            "Moving: syncing writes to disk…"
        )
    );
    assert!(progress_fraction(&syncing).is_some_and(|v| v > 0.99 && v < 1.0));

    // Lote de arquivos de 0 byte calcula ETA pela taxa de arquivos/s.
    let empty_batch = OperationProgress {
        phase: OperationPhase::Copying,
        total_files: 1_000,
        completed_files: 250,
        total_bytes: 0,
        completed_bytes: 0,
        bytes_per_second: 0.0,
        files_per_second: 250.0,
        ..Default::default()
    };
    assert_eq!(eta_for(&empty_batch), "3s");
    assert_eq!(fmt_eta(100, 1_000.0), "< 1s");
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

#[test]
fn operations_panel_in_explorer_passes_a11y_and_renders_full_width_cards() {
    let folder = Folder::new("operacoes-painel-inferior");
    let mut problems = Vec::new();
    for (dark, width) in [(true, 1200.0), (false, 800.0), (true, 500.0)] {
        let mut rt = open(&folder.0, (width, 800.0), dark);
        rt.update(|s, _| {
            s.page = pages::Page::Explorer;
            s.ops_open = true;
            s.ctrl.state.operations = tasks();
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);

        let panel_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("operations-panel"))
            .expect("operations-panel visível")
            .rect;
        let card_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("op-1"))
            .expect("op-1 visível")
            .rect;
        assert!(
            card_rect[2] >= panel_rect[2] - 48.0,
            "card estreito demais ({width}px): card={card_rect:?} panel={panel_rect:?}"
        );
        let bars: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.role == "progressbar")
            .collect();
        assert_eq!(bars.len(), 5, "todas as 5 tarefas devem ter barra");
        for bar in bars {
            assert!(
                bar.rect[2] >= card_rect[2] - 40.0 && bar.rect[3] >= 4.0,
                "barra mal dimensionada ({width}px): {bar:?}"
            );
        }
        for issue in rt.a11y_audit_with(&A11yAuditOptions::new().with_contrast(true)) {
            problems.push(format!("painel, escuro={dark}, {width}px: {issue:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn completed_card_keeps_average_throughput_and_cancelling_disables_stop() {
    let folder = Folder::new("operacoes-velocidade");
    let mut rt = open_operations(&folder, 1200.0, true);
    let texts: Vec<String> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.accessible_name)
        .collect();
    // A tarefa concluída (id 3) tem bytes_per_second = 512 MiB/s e files_per_second = 140.
    let rate_hits = texts
        .iter()
        .filter(|s| s.contains("512,0 MB/s") || s.contains("512.0 MB/s"))
        .count();
    assert!(
        rate_hits >= 2,
        "esperava taxa na cópia em andamento e na tarefa concluída; textos={texts:?}"
    );
    rt.click("cancel-1");
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    let cancel_btn = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("cancel-1"))
        .expect("botão cancelar continua visível desabilitado");
    assert!(
        cancel_btn.disabled,
        "botão cancelar deve ficar desabilitado enquanto cancela"
    );
}

#[test]
fn issues_modal_wraps_long_unbroken_paths_inside_dialog_bounds() {
    let folder = Folder::new("operacoes-ocorrencias-wrap");
    let mut rt = open_operations(&folder, 900.0, true);
    let long_path = "/home/germano/Documentos/Arquivos/Programacao/Rust/GTProcess/.git/objects/01/371afe620de4f4d31d7630b9b11beeddadca25";
    rt.update(|s, _| {
        if let Some(err_task) = s.ctrl.state.operations.iter_mut().find(|t| t.id == 5) {
            err_task.error_count = 1;
            err_task.error_samples = vec![format!("{long_path}: Permissão negada (os error 13)")];
        }
    });
    rt.settle_all();
    rt.frame(1.0 / 60.0);
    rt.click("errors-5");
    rt.settle_all();
    rt.frame(1.0 / 60.0);

    let els = rt.elements();
    let modal = els
        .iter()
        .find(|e| e.role == "alertdialog" || e.role == "dialog")
        .unwrap_or_else(|| panic!("diálogo de ocorrências aberto; els={els:#?}"));
    let body_el = els
        .iter()
        .find(|e| {
            e.text
                .as_deref()
                .or(e.accessible_name.as_deref())
                .is_some_and(|s| s.contains("371afe620de4f4d31d7630b9b11beeddadca25"))
        })
        .unwrap_or_else(|| panic!("texto com o caminho completo visível; els={els:#?}"));
    let modal_right = modal.rect[0] + modal.rect[2];
    let body_right = body_el.rect[0] + body_el.rect[2];
    assert!(
        body_right <= modal_right + 1.0 && body_el.rect[3] >= 54.0,
        "caminho longo sem espaços não quebrou dentro do diálogo: body={:?} modal={:?}",
        body_el.rect,
        modal.rect
    );
}

#[test]
fn limpar_o_historico_durante_a_copia_nao_esconde_um_erro_novo() {
    let dir = Folder::new("ops-erro-apos-limpar");
    let mut rt = open(&dir.0, (800., 560.), true);
    rt.update(|s, _| {
        s.ctrl.state.operations = tasks();
        s.show_ops_panel();
    });
    rt.frame(1. / 60.);
    rt.click("clear-operations");
    rt.update(|s, _| {
        let ops = &mut s.ctrl.state.operations;
        for task in ops.iter_mut() {
            task.is_running = false;
        }
        ops[0].error_count = 1;
        ops[0].error_samples = vec!["Falha ao copiar o arquivo.".into()];
    });
    rt.frame(1. / 60.);
    assert!(rt.find("operations-panel").is_some());
    rt.click("errors-1");
    assert!(matches!(
        rt.state.modal,
        Some(Modal::Message { error: true, .. })
    ));
}

#[test]
fn a_copia_ativa_e_seu_cancelamento_ficam_visiveis_acima_do_historico() {
    let dir = Folder::new("ops-copia-primeiro");
    for (width, height, all) in [
        (480., 420., false),
        (480., 420., true),
        (630., 420., true),
        (800., 540., false),
        (1200., 720., false),
    ] {
        let mut rt = open(&dir.0, (width, height), true);
        rt.update(|s, _| {
            if all {
                s.ctrl.state.settings.toolbar_commands = Some(
                    crate::gui::app::ToolbarAction::GROUPS
                        .into_iter()
                        .flatten()
                        .map(|cmd| cmd.info().0.to_owned())
                        .collect(),
                );
            }
            s.ops_open = true;
            s.ctrl.state.operations = tasks();
            s.ctrl.state.operations.remove(1);
        });
        rt.settle_all();
        rt.frame(1. / 60.);
        let [_, top, _, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("operations-panel"))
            .unwrap()
            .rect;
        let (x, y) = rt.find("cancel-1").unwrap();
        assert!(
            y >= top && y < top + h,
            "Cancelar fora do painel de {width} px: {y}, {top} + {h}"
        );
        assert!(rt.find("op-1").unwrap().1 < rt.find("op-5").unwrap().1);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!(rt.state.ctrl.state.operations[0].is_cancelling());
    }
}
