//! Medição da pesquisa por conteúdo, sem a interface. Fica fora do `cargo test` comum (`#[ignore]`):
//!
//!   GT_BENCH_SRC=<pasta> GT_BENCH_TEXT=<texto> [GT_BENCH_MODE=literal|regex|boolean] [GT_BENCH_CASE=1]
//!   [GT_BENCH_WORD=1] [GT_BENCH_ENCODING=auto|flex|utf8|1252] [GT_BENCH_WORKERS=n] [GT_BENCH_ROUNDS=5]
//!   cargo test --release --test bench_search -- --ignored --nocapture
//!
//! A pasta só é lida. A primeira rodada aquece o cache de leitura e não entra na mediana.
use std::path::PathBuf;

use gt_files::app::search_service::FileSearchService;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentEncoding, ContentSearchMode, SearchRequest};

fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

#[test]
#[ignore]
fn bench_content_search() {
    let src = PathBuf::from(std::env::var_os("GT_BENCH_SRC").expect("GT_BENCH_SRC"));
    let text = std::env::var("GT_BENCH_TEXT").expect("GT_BENCH_TEXT");
    let rounds: usize = std::env::var("GT_BENCH_ROUNDS").map_or(5, |r| r.parse().unwrap());
    let mut req = SearchRequest {
        contents_query: text.clone(),
        contents_mode: match std::env::var("GT_BENCH_MODE").as_deref() {
            Ok("regex") => ContentSearchMode::RegularExpression,
            Ok("boolean") => ContentSearchMode::Boolean,
            _ => ContentSearchMode::Literal,
        },
        content_encoding: match std::env::var("GT_BENCH_ENCODING").as_deref() {
            Ok("flex") => ContentEncoding::AutoUtf8OrLatin1,
            Ok("utf8") => ContentEncoding::Utf8,
            Ok("1252") => ContentEncoding::Windows1252,
            _ => ContentEncoding::Automatic,
        },
        match_case: flag("GT_BENCH_CASE"),
        whole_word: flag("GT_BENCH_WORD"),
        search_subfolders: true,
        show_hidden: true,
        ..Default::default()
    };
    if let Ok(w) = std::env::var("GT_BENCH_WORKERS") {
        req.content_workers = w.parse().unwrap();
    }

    let mut times = Vec::new();
    for round in 0..=rounds {
        let res = FileSearchService::search::<fn(_)>(&src, &req, CancelToken::new(), None).unwrap();
        let ms = res.elapsed.as_secs_f64() * 1000.0;
        println!(
            "rodada {round}\tms {ms:.1}\texaminados {}\tachados {}\tlinhas {}\tbinarios {}\terros {}",
            res.examined_files,
            res.files.len(),
            res.matching_lines,
            res.skipped_binary,
            res.errors
        );
        if round > 0 {
            times.push(ms);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "mediana_ms {:.1}\tmin_ms {:.1}\tmax_ms {:.1}\ttexto {text:?}\tworkers {}",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1],
        req.content_workers
    );
}

/// Só o leitor de conteúdo, sem a travessia nem a fila: a lista de arquivos é montada antes e
/// dividida entre as threads por um contador. Mostra quanto do tempo é do motor e quanto é do
/// caminho até ele.
#[test]
#[ignore]
fn bench_worker_only() {
    use gt_files::app::find_text_worker::FindTextContentWorker;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Instant;

    let src = PathBuf::from(std::env::var_os("GT_BENCH_SRC").expect("GT_BENCH_SRC"));
    let text = std::env::var("GT_BENCH_TEXT").expect("GT_BENCH_TEXT");
    let rounds: usize = std::env::var("GT_BENCH_ROUNDS").map_or(5, |r| r.parse().unwrap());
    let workers: usize = std::env::var("GT_BENCH_WORKERS").map_or(32, |w| w.parse().unwrap());
    let encoding = match std::env::var("GT_BENCH_ENCODING").as_deref() {
        Ok("flex") => ContentEncoding::AutoUtf8OrLatin1,
        _ => ContentEncoding::Automatic,
    };
    let mut files = Vec::new();
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let ft = entry.file_type().unwrap();
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                files.push(entry.path());
            }
        }
    }
    let mut times = Vec::new();
    for round in 0..=rounds {
        let next = AtomicUsize::new(0);
        let (hits, skipped) = (AtomicU64::new(0), AtomicU64::new(0));
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    let cancel = CancelToken::new();
                    let mut worker = FindTextContentWorker::with_options(
                        &text,
                        flag("GT_BENCH_CASE"),
                        false,
                        encoding,
                    )
                    .unwrap();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = files.get(i) else { break };
                        match worker.search_file(path, &cancel) {
                            Ok(sum) if sum.matching_lines > 0 => {
                                hits.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(_) => {}
                            Err(_) => {
                                skipped.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                });
            }
        });
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "rodada {round}\tms {ms:.1}\texaminados {}\tachados {}\tlinhas 0\tbinarios {}\terros 0",
            files.len(),
            hits.load(Ordering::Relaxed),
            skipped.load(Ordering::Relaxed)
        );
        if round > 0 {
            times.push(ms);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "mediana_ms {:.1}\tmin_ms {:.1}\tmax_ms {:.1}",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1]
    );
}
