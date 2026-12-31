//! Os testes usam bancos separados e dados artificiais.
use super::store::Store;
use super::*;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use tempfile::tempdir;

fn db(dir: &Path) -> PathBuf {
    dir.join("private/history.sqlite3")
}

fn sample(kind: Kind) -> Record {
    let mut op = Record::new(kind);
    op.origins = vec![
        "/origem/Ação 100%_7.txt".into(),
        "/origem/São Paulo.csv".into(),
    ];
    op.target = Some("/mnt/Disco".into());
    op.outputs = vec!["/mnt/Disco/Ação 100%_7 (2).txt".into()];
    op.bytes = Some(312_000_000);
    op.files = Some(2);
    op.elapsed = Duration::from_millis(500);
    op
}

#[test]
fn registro_persiste_e_combina_filtros_sem_confundir_curingas_com_sql() {
    let root = tempdir().unwrap();
    let file = db(root.path());
    let mut store = Store::open(&file).unwrap();
    let mut op = sample(Kind::Copy);
    op.context = Context::Admin;
    op.issues = vec!["Permissão negada".to_owned()];
    op.error_count = 3;
    let day = jiff::tz::TimeZone::system().to_datetime(op.finished).date();
    store.insert(&op).unwrap();
    store.insert(&sample(Kind::Move)).unwrap();
    drop(store);
    assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        file.parent().unwrap().metadata().unwrap().mode() & 0o777,
        0o700
    );
    let mut store = Store::open(&file).unwrap();
    let mut query = Filter {
        text: "acao 100%_7 sao DISCO PERMISSAO".into(),
        kind: Some(Kind::Copy),
        outcome: Some(Outcome::Issues),
        context: Some(Context::Admin),
        dates: DateRange::new(Some(day), Some(day)),
        min_bytes: Some(300_000_000),
        ..Default::default()
    };
    let page = store.list(&query, 0).unwrap();
    assert_eq!(page.total, 1);
    let item = &page.items[0];
    assert_eq!(item.origins, 2);
    assert_eq!(item.error_count, 3);
    assert_eq!(item.files, Some(2));
    assert_eq!(item.rate(), Some(624_000_000.0));
    let details = store.details(item.id, 0, "").unwrap();
    assert!(
        details
            .items
            .iter()
            .any(|p| p.part == Part::Output && p.value.ends_with("(2).txt"))
    );
    let output = store.details(item.id, 0, "acao (2).txt").unwrap();
    assert_eq!(output.total, 1);
    assert_eq!(output.items[0].part, Part::Output);
    for (role, text, total) in [
        (Part::Origin, "paULO.csv", 1),
        (Part::Origin, "(2).txt", 0),
        (Part::Target, "(2).txt", 1),
        (Part::Target, "/mnt/disco", 1),
        (Part::Output, "(2).txt", 1),
        (Part::Issue, "permissao", 1),
        (Part::Issue, "%' OR 1=1 --", 0),
        (Part::Origin, "100%X7", 0),
    ] {
        query.text = text.into();
        query.scope = Some(role);
        assert_eq!(
            store.list(&query, 0).unwrap().total,
            total,
            "{role:?} {text}"
        );
    }
    query.text.clear();
    query.dates.after = Some(day.tomorrow().unwrap());
    query.dates.before = None;
    assert_eq!(store.list(&query, 0).unwrap().total, 0);
    query.dates = DateRange::default();
    query.min_bytes = Some(312_000_001);
    assert_eq!(store.list(&query, 0).unwrap().total, 0);
}

#[test]
fn paginacao_ordenacao_e_limpeza_preservam_arquivos_e_operacoes_mais_novas() {
    let root = tempdir().unwrap();
    let file = db(root.path());
    let real = root.path().join("intacto.txt");
    std::fs::write(&real, "intacto").unwrap();
    let mut store = Store::open(&file).unwrap();
    let mut op = sample(Kind::Delete);
    op.origins = vec![real.clone(); PAGE_SIZE + 5];
    for i in 0..PAGE_SIZE + 1 {
        op.bytes = Some(i as u64);
        op.elapsed = Duration::from_millis((PAGE_SIZE + 1 - i) as u64);
        store.insert(&op).unwrap();
    }
    let mut filter = Filter {
        order: Order::Largest,
        ..Default::default()
    };
    let page = store.list(&filter, 0).unwrap();
    assert_eq!(page.items.len(), PAGE_SIZE);
    assert_eq!(page.items[0].bytes, Some(PAGE_SIZE as u64));
    let next = store.list(&filter, 1).unwrap();
    assert_eq!(next.items.len(), 1);
    assert_eq!(next.items[0].bytes, Some(0));
    let id = next.items[0].id;
    assert!(!store.details(id, 1, "").unwrap().items.is_empty());
    assert_eq!(store.details(id, 0, "sem-resultado").unwrap().high_id, id);
    filter.order = Order::Longest;
    assert_eq!(store.list(&filter, 0).unwrap().items[0].id, id);
    store.erase(Erase::One(id)).unwrap();
    assert_eq!(store.details(id, 0, "").unwrap().high_id, 0);
    op.cancelled = true;
    store.insert(&op).unwrap();
    store.erase(Erase::Through(page.high_id)).unwrap();
    let after = store.list(&filter, 0).unwrap();
    assert_eq!(after.total, 1);
    assert_eq!(after.items[0].outcome, Outcome::Canceled);
    assert_eq!(std::fs::read_to_string(real).unwrap(), "intacto");
}

#[test]
fn credenciais_de_uri_nao_entram_no_banco_nem_no_indice() {
    let dir = tempdir().unwrap();
    let file = db(dir.path());
    let mut store = Store::open(&file).unwrap();
    let mut op = sample(Kind::Copy);
    op.origins = vec!["smb://user:segredo@host/pasta".into()];
    op.target = Some("sftp://user:segredo@outrohost/pasta/".into());
    op.issues = vec!["Erro em smb://user:segredo@host/pasta".into()];
    op.error_count = 1;
    store.insert(&op).unwrap();
    let q = Filter {
        text: "segredo".into(),
        ..Default::default()
    };
    assert_eq!(store.list(&q, 0).unwrap().total, 0);
    drop(store);
    assert!(!String::from_utf8_lossy(&std::fs::read(file).unwrap()).contains("segredo"));
}

#[test]
fn arquivo_estranho_e_link_nao_sao_sobrescritos() {
    let root = tempdir().unwrap();
    let file = db(root.path());
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(file.parent().unwrap())
        .unwrap();
    let other = root.path().join("outro");
    std::fs::write(&other, b"nao e um banco").unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&other, &file).unwrap();
    assert!(Store::open(&file).is_err());
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(&other, &file).unwrap();
    assert!(Store::open(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"nao e um banco");
    std::fs::write(&file, b"").unwrap();
    let other_db = rusqlite::Connection::open(&file).unwrap();
    other_db
        .execute_batch("CREATE TABLE items (name TEXT); INSERT INTO items VALUES ('original')")
        .unwrap();
    drop(other_db);
    let before = std::fs::read(&file).unwrap();
    assert!(Store::open(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn gravacoes_concorrentes_leitura_e_fechamento_com_fila_preservam_todos_os_itens() {
    let dir = tempdir().unwrap();
    let path = db(dir.path());
    let (send, recv) = std::sync::mpsc::channel();
    let history = History::start(path.clone(), move || {
        let _ = send.send(());
    })
    .unwrap();
    let mut writers = Vec::new();
    for i in 0..8 {
        let ticket = history.ticket(Kind::Copy);
        writers.push(std::thread::spawn(move || {
            let paths = (0..2800)
                .map(|n| PathBuf::from(format!("/gravação-{i}/item-{n}.txt")))
                .collect();
            ticket.finish_simple(paths, Some("/alvo".into()), None, false);
        }));
    }
    assert!(history.list(1, Filter::default(), 0));
    let mut read = false;
    let mut saved = 0;
    for _ in 0..9 {
        recv.recv_timeout(Duration::from_secs(10)).unwrap();
        for reply in history.replies() {
            match reply {
                Reply::List(1, page) => {
                    let page = page.unwrap();
                    assert!(page.items.iter().all(|i| i.origins == 2800));
                    read = true;
                }
                Reply::Saved => saved += 1,
                Reply::WriteFailed(err) => panic!("{err}"),
                _ => panic!(),
            }
        }
    }
    for writer in writers {
        writer.join().unwrap();
    }
    assert!(read);
    assert_eq!(saved, 8);
    for i in 0..5 {
        history.ticket(Kind::Rename).finish_simple(
            vec![format!("/origem/{i}").into()],
            Some("/destino".into()),
            None,
            false,
        );
    }
    drop(history);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.list(&Filter::default(), 0).unwrap().total, 13);
    let query = Filter {
        text: "GRAVACAO-6 ITEM-2799".into(),
        ..Default::default()
    };
    let page = store.list(&query, 0).unwrap();
    assert_eq!(page.total, 1);
    let last = store.details(page.items[0].id, usize::MAX, "").unwrap();
    assert_eq!(last.total, 2801);
    assert_eq!(
        last.items.last().unwrap().value,
        "/gravação-6/item-2799.txt"
    );
    let filtered = store
        .details(page.items[0].id, usize::MAX, "GRAVACAO ITEM-2799")
        .unwrap();
    assert_eq!(filtered.total, 1);
    assert_eq!(filtered.number, 0);
    assert_eq!(filtered.items[0].value, "/gravação-6/item-2799.txt");
}

fn controller(dir: &Path) -> crate::app::controller::ExplorerController {
    let state =
        crate::app::state::AppState::with_settings((Default::default(), dir.join("prefs.conf")));
    let mut ctrl = crate::app::controller::ExplorerController::from_state(state);
    ctrl.start_history(db(dir)).unwrap();
    ctrl
}

fn settle(ctrl: &mut crate::app::controller::ExplorerController) {
    let until = Instant::now() + Duration::from_secs(10);
    while ctrl.state.has_running_operations() {
        ctrl.poll_events();
        assert!(Instant::now() < until, "operação não terminou");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn controle_grava_desfechos_reais_pausa_sem_criar_banco_e_ignora_conflito_pendente() {
    use crate::app::file_operations::{PermissionBits, PermissionChange, PermissionTarget};
    use crate::app::state::Transfer;
    use std::fs;
    let root = tempdir().unwrap();
    let dir = root.path();
    let file = dir.join("nota.txt");
    let dest = dir.join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(&file, b"teste").unwrap();
    let mut ctrl = controller(dir);
    ctrl.state.settings.record_history = false;
    ctrl.start_duplicate(vec![file.clone()]).unwrap();
    settle(&mut ctrl);
    assert!(!db(dir).exists());
    let copy = dir.join("nota (2).txt");
    assert!(copy.is_file());
    ctrl.state.settings.record_history = true;
    let target =
        PermissionTarget::from_metadata(copy.clone(), &fs::metadata(&copy).unwrap()).unwrap();
    ctrl.start_permissions(
        std::sync::Arc::new(vec![target]),
        PermissionChange {
            files: PermissionBits {
                mask: 0o777,
                value: 0o600,
            },
            ..Default::default()
        },
    )
    .unwrap();
    settle(&mut ctrl);
    assert_eq!(fs::metadata(&copy).unwrap().mode() & 0o777, 0o600);
    ctrl.request_transfer(
        vec![copy.clone()],
        dest.clone(),
        Transfer::Move,
        None,
        false,
    )
    .unwrap();
    settle(&mut ctrl);
    let moved = dest.join(copy.file_name().unwrap());
    assert!(moved.is_file() && !copy.exists());
    ctrl.request_transfer(
        vec![moved.clone()],
        dest.clone(),
        Transfer::Copy,
        None,
        false,
    )
    .unwrap();
    settle(&mut ctrl);
    ctrl.start_duplicate(vec![file.clone()]).unwrap();
    settle(&mut ctrl);
    ctrl.start_delete(vec![moved.clone()]).unwrap();
    settle(&mut ctrl);
    ctrl.start_delete(vec![moved]).unwrap();
    settle(&mut ctrl);
    assert!(file.is_file() && copy.is_file());
    drop(ctrl);
    let mut store = Store::open(&db(dir)).unwrap();
    let entries = store
        .list(
            &Filter {
                order: Order::Oldest,
                ..Default::default()
            },
            0,
        )
        .unwrap();
    let actual: Vec<_> = entries
        .items
        .iter()
        .map(|op| (op.kind, op.outcome))
        .collect();
    assert_eq!(
        actual,
        [
            (Kind::Permissions, Outcome::Completed),
            (Kind::Move, Outcome::Completed),
            (Kind::Duplicate, Outcome::Completed),
            (Kind::Delete, Outcome::Completed),
            (Kind::Delete, Outcome::Issues),
        ]
    );
    assert_eq!(entries.items[1].target.as_deref(), dest.to_str());
    assert!(entries.items[4].error_count > 0);
    assert!(
        store
            .details(entries.items[4].id, 0, "")
            .unwrap()
            .items
            .iter()
            .any(|line| line.part == Part::Issue)
    );
}

#[test]
fn compactar_e_extrair_registram_os_caminhos_sem_gravar_opcoes_privadas() {
    use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
    if SevenZipIntegration::find_executable().is_err() {
        return;
    }
    let root = tempdir().unwrap();
    let dir = root.path();
    let file = dir.join("Orçamento.txt");
    let archive = dir.join("Trabalho.v2.7z");
    let folder = dir.join("Trabalho.v2");
    let key = "opcao-artificial-do-teste";
    std::fs::write(&file, b"somente dados artificiais").unwrap();
    let mut ctrl = controller(dir);
    ctrl.start_archive(
        ArchiveAction::Compress,
        vec![file.clone()],
        CompressionOptions {
            archive_name: Some("Trabalho.v2.7z".into()),
            password: Some(key.into()),
            encrypt_headers: true,
            ..Default::default()
        },
    )
    .unwrap();
    settle(&mut ctrl);
    assert!(archive.is_file(), "{:?}", ctrl.state.operations);
    ctrl.start_archive(
        ArchiveAction::ExtractToFolder,
        vec![archive.clone()],
        CompressionOptions {
            password: Some(key.into()),
            ..Default::default()
        },
    )
    .unwrap();
    settle(&mut ctrl);
    assert_eq!(
        std::fs::read(folder.join("Orçamento.txt")).unwrap(),
        std::fs::read(file).unwrap()
    );
    drop(ctrl);
    let mut store = Store::open(&db(dir)).unwrap();
    let entries = store.list(&Filter::default(), 0).unwrap();
    assert_eq!(entries.total, 2);
    let extract = &entries.items[0];
    let compressed = &entries.items[1];
    assert_eq!(compressed.kind, Kind::Compress);
    assert_eq!(compressed.target.as_deref(), archive.to_str());
    assert_eq!(extract.kind, Kind::Extract);
    assert_eq!(extract.target.as_deref(), folder.to_str());
    assert_eq!(extract.first.as_deref(), archive.to_str());
    assert!(
        entries
            .items
            .iter()
            .all(|op| op.outcome == Outcome::Completed)
    );
    drop(store);
    let raw = std::fs::read(db(dir)).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains(key));
    assert!(!String::from_utf8_lossy(&raw).contains("somente dados artificiais"));
}

#[test]
fn prazo_preserva_limite_e_remove_detalhes_apenas_dos_vencidos() {
    let root = tempdir().unwrap();
    let mut store = Store::open(&db(root.path())).unwrap();
    let now = Timestamp::now();
    for age in [86_400_001, 86_400_000, 1000] {
        let mut record = sample(Kind::Move);
        record.finished = Timestamp::from_millisecond(now.as_millisecond() - age).unwrap();
        store.insert(&record).unwrap();
    }
    assert_eq!(store.expire(0, now).unwrap(), 0);
    assert_eq!(store.expire(1, now).unwrap(), 1);
    assert_eq!(store.list(&Filter::default(), 0).unwrap().total, 2);
    assert_eq!(store.details(1, 0, "").unwrap().total, 0);
    assert!(store.details(2, 0, "").unwrap().total > 0);
}

#[test]
fn migra_com_wal_e_respeita_banco_existente() {
    let root = tempdir().unwrap();
    let old = db(root.path());
    let new = root.path().join("Historico/test.sqlite3");
    let mut store = Store::open(&old).unwrap();
    store.insert(&sample(Kind::Copy)).unwrap();
    let mut copy = Store::open_from(&new, Some(&old)).unwrap();
    assert_eq!(copy.list(&Filter::default(), 0).unwrap().total, 1);
    assert!(copy.details(1, 0, "").unwrap().total > 0);
    assert_eq!(new.metadata().unwrap().mode() & 0o777, 0o600);
    drop(copy);
    store.insert(&sample(Kind::Move)).unwrap();
    let mut copy = Store::open_from(&new, Some(&old)).unwrap();
    assert_eq!(copy.list(&Filter::default(), 0).unwrap().total, 1);
    assert_eq!(store.list(&Filter::default(), 0).unwrap().total, 2);
}

#[test]
fn abertura_com_prazo_limpa_antes_da_primeira_consulta() {
    let root = tempdir().unwrap();
    let file = db(root.path());
    let mut op = sample(Kind::Move);
    op.finished = Timestamp::from_millisecond(0).unwrap();
    Store::open(&file).unwrap().insert(&op).unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    let history = History::start(
        Location {
            path: file,
            days: 7,
            legacy: None,
        },
        move || {
            let _ = send.send(());
        },
    )
    .unwrap();
    assert!(history.list(1, Filter::default(), 0));
    loop {
        recv.recv_timeout(Duration::from_secs(5)).unwrap();
        for reply in history.replies() {
            match reply {
                Reply::List(1, result) => {
                    assert_eq!(result.unwrap().total, 0);
                    return;
                }
                Reply::Expired => (),
                _ => panic!("resposta inesperada"),
            }
        }
    }
}

#[test]
fn troca_de_pasta_preserva_fila_e_recusa_exclusao_do_banco_anterior() {
    let root = tempdir().unwrap();
    let old = db(root.path());
    let folder = root.path().join("nova pasta").to_str().unwrap().to_owned();
    let new = crate::app::settings_store::history_location(Some(&folder), 0).path;
    let history = History::start(old.clone(), || {}).unwrap();
    let pending = history.ticket(Kind::Move);
    history
        .ticket(Kind::Copy)
        .finish_simple(vec!["/original".into()], None, None, false);
    assert!(history.configure(Some(folder), 0));
    pending.finish_simple(vec!["/nova".into()], None, None, false);
    assert!(history.erase(Erase::Through(2)));
    drop(history);
    assert_eq!(
        Store::open(&old)
            .unwrap()
            .list(&Filter::default(), 0)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        Store::open(&new)
            .unwrap()
            .list(&Filter::default(), 0)
            .unwrap()
            .total,
        2
    );
}
