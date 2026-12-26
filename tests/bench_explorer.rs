//! CARGO_TARGET_DIR=target/bench GT_NO_BUMP=1 cargo test --locked --release --no-default-features --test bench_explorer -- --ignored --nocapture
use std::hint::black_box;
use std::time::Instant;

use gt_files::core::matcher::FileSearchMatcher;
use gt_files::core::models::{ExplorerItem, SortColumn, sort_indices};
use gt_files::core::search_results::ResultRows;

fn measure(name: &str, mut run: impl FnMut() -> usize) {
    let expected = run();
    let mut times = [0.; 11];
    for time in &mut times {
        let start = Instant::now();
        assert_eq!(black_box(run()), expected);
        *time = start.elapsed().as_secs_f64() * 1000.;
    }
    times.sort_by(f64::total_cmp);
    println!("{name} {:.3} ms ({expected})", times[times.len() / 2]);
}

#[test]
#[ignore]
fn explorer() {
    let roots: Vec<_> = (0..1_000)
        .map(|i| std::path::PathBuf::from(format!("/data/projetos/fontes/arquivo-{i:04}.p")))
        .collect();
    measure("normalize_roots", || {
        gt_files::core::paths::normalize_roots(&roots).len()
    });
    const N: usize = 100_000;
    let items: Vec<_> = (0..N)
        .map(|i| {
            let j = (i * 7919) % N;
            let stem = if j.is_multiple_of(3) {
                "Relatório"
            } else {
                "Report"
            };
            let name = format!("{stem}-{j:06}.txt");
            ExplorerItem {
                full_path: format!("/projetos/Documentação/resultados/{}/{name}", j % 100).into(),
                name,
                is_directory: false,
                is_symlink: false,
                created: None,
                modified: None,
                accessed: None,
                extension: "TXT".into(),
                size: 1024,
                content_matches: None,
            }
        })
        .collect();
    for pattern in ["*.txt", "R*o??-0*7.txt", "*.*", "relatório"] {
        let m = FileSearchMatcher::compile(Some(pattern), false);
        measure(pattern, || {
            items.iter().filter(|i| m.matches(&i.name)).count()
        });
    }
    let indices: Vec<_> = (0..N).collect();
    for column in [SortColumn::Name, SortColumn::Location] {
        measure(&format!("{column:?}"), || {
            let mut order = indices.clone();
            sort_indices(&items, &mut order, column, true);
            black_box(order)[N / 2]
        });
    }
    measure("ResultRows", || {
        ResultRows::build(&items, &indices, (SortColumn::Location, true)).len()
    });
}

#[test]
#[ignore]
fn decoding() {
    use gt_files::app::content_reader::{ResolvedEncoding, StrictStreamDecoder};
    let text = "Texto para busca com ação e emoji 😀, acentuação e U+FFFF.\r\n".repeat(16_384);
    for (encoding, bytes) in [
        (ResolvedEncoding::Utf8, text.as_bytes().to_owned()),
        (
            ResolvedEncoding::Utf16Le,
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ),
        (
            ResolvedEncoding::Utf32Be,
            text.chars()
                .flat_map(|ch| (ch as u32).to_be_bytes())
                .collect(),
        ),
        (
            ResolvedEncoding::EncodingRs(encoding_rs::WINDOWS_1252),
            encoding_rs::WINDOWS_1252.encode(&text).0.into_owned(),
        ),
    ] {
        let mut output = String::with_capacity(text.len());
        measure(&format!("{encoding:?}"), || {
            output.clear();
            let mut decoder = StrictStreamDecoder::new(encoding);
            for chunk in bytes.chunks(32_768) {
                decoder.decode_chunk(chunk, false, &mut output).unwrap();
            }
            decoder.decode_chunk(&[], true, &mut output).unwrap();
            black_box(output.len())
        });
        if !matches!(encoding, ResolvedEncoding::EncodingRs(_)) {
            assert_eq!(output, text);
        }
    }
}
