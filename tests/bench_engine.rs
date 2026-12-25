//! Medição do motor de cópia e de exclusão, sem a interface, igual nos dois sistemas. Fica fora
//! do `cargo test` comum (`#[ignore]`):
//!
//!   GT_BENCH_SRC=<pasta> GT_BENCH_DST=<pasta de trabalho> [GT_BENCH_THREADS=32/8] [GT_BENCH_ROUNDS=3]
//!   cargo test --release --test bench_engine -- --ignored --nocapture
//!
//! A origem só é lida. Cada rodada copia a origem para dentro de GT_BENCH_DST e apaga essa cópia
//! com o próprio motor; nada que já existia é tocado (a rodada para se a cópia já existir).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::core::operation_progress::{CancelToken, OperationProgress};

#[test]
#[ignore]
fn bench_copy_and_delete() {
    let src = PathBuf::from(std::env::var_os("GT_BENCH_SRC").expect("GT_BENCH_SRC"));
    let dst = PathBuf::from(std::env::var_os("GT_BENCH_DST").expect("GT_BENCH_DST"));
    let threads = std::env::var("GT_BENCH_THREADS").unwrap_or_else(|_| "32/8".into());
    let (scanners, workers) = threads
        .split_once('/')
        .expect("GT_BENCH_THREADS=varredura/cópia");
    let (scanners, workers): (usize, usize) = (scanners.parse().unwrap(), workers.parse().unwrap());
    let rounds: usize = std::env::var("GT_BENCH_ROUNDS").map_or(3, |r| r.parse().unwrap());
    let copy = dst.join(src.file_name().expect("nome da origem"));
    assert!(
        src.is_dir() && dst.is_dir(),
        "origem e destino precisam ser pastas existentes"
    );

    for round in 1..=rounds {
        assert!(
            !copy.exists(),
            "{} já existe; a medição não apaga o que não criou",
            copy.display()
        );
        let start = Instant::now();
        // Momento em que cada fase começou, para ver onde o tempo vai.
        let phases = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = Arc::clone(&phases);
        let res = FileOperationService::copy(
            std::slice::from_ref(&src),
            &dst,
            scanners,
            workers,
            CancelToken::new(),
            1,
            CopyConflictMode::Rename,
            Some(move |p: OperationProgress| {
                let name = format!("{:?}", p.phase);
                let mut seen = seen.lock().unwrap();
                if !seen.iter().any(|s| s.starts_with(&name)) {
                    seen.push(format!("{name}@{}", start.elapsed().as_millis()));
                }
            }),
        );
        let copy_ms = start.elapsed().as_millis();
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let start = Instant::now();
        let del = FileOperationService::delete::<fn(_)>(
            std::slice::from_ref(&copy),
            scanners,
            workers,
            CancelToken::new(),
            1,
            None,
        );
        let delete_ms = start.elapsed().as_millis();
        assert!(del.errors.is_empty(), "{:?}", del.errors);
        assert!(!copy.exists());
        println!(
            "rodada {round}\tcopia_ms {copy_ms}\texclusao_ms {delete_ms}\titens {}\tbytes {}\tthreads {threads}\tfases {}",
            res.processed,
            res.bytes,
            phases.lock().unwrap().join(" ")
        );
    }
}
