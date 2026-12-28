//! Rode em processo próprio com `cargo test --test bench_memory -- --ignored --nocapture`.
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use gt_files::app::controller::ExplorerController;
use gt_files::core::search_query::{ContentEncoding, SearchRequest};

// O mesmo alocador do executável. O teste mede a devolução de páginas ao Linux.
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn anonymous_kib() -> u64 {
    fs::read_to_string("/proc/self/smaps_rollup")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("Anonymous:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn wait(ctrl: &mut ExplorerController) {
    let start = Instant::now();
    while ctrl.state.is_loading {
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(5));
        ctrl.poll_events();
    }
}

#[test]
#[ignore = "Mede a memória anônima do processo com 800 mil linhas de resultados"]
fn limpar_pesquisa_devolve_memoria_ao_linux_em_repouso() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let text = "total de registros\n".repeat(200);
    for i in 0..4000 {
        fs::write(sub.join(format!("{i}.txt")), &text).unwrap();
    }
    let mut ctrl = ExplorerController::new();
    ctrl.navigate(dir.path().to_owned(), false);
    wait(&mut ctrl);
    let before = anonymous_kib();
    for _ in 0..2 {
        ctrl.start_advanced_search(SearchRequest {
            contents_query: "total".into(),
            content_encoding: ContentEncoding::AutoUtf8OrLatin1,
            search_subfolders: true,
            ..Default::default()
        })
        .unwrap();
        wait(&mut ctrl);
        let result = ctrl.state.last_search_result.as_ref().unwrap();
        assert_eq!(result.matching_lines, 800_000);
        let loaded = anonymous_kib();
        assert!(loaded > before);
        ctrl.clear_search();
        wait(&mut ctrl);
        // Sem outra busca ou alocação grande para forçar a coleta. Há folga
        // para as threads que continuam ativas e a variação entre máquinas.
        let start = Instant::now();
        let target = before + (loaded - before) / 2;
        let mut after = anonymous_kib();
        while after > target && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(50));
            after = anonymous_kib();
        }
        println!("KiB anônimos antes {before}, com resultados {loaded}, depois {after}");
        assert!(after <= target, "a maior parte das prévias ficou na RAM");
    }
}
