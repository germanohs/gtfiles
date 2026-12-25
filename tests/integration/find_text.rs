//! Localizar um texto dentro de um arquivo: contagem de linhas, trechos e destaques.
use std::fs::{self, File};
use std::io::Write;
use tempfile::TempDir;

use gt_files::app::find_text_worker::FindTextContentWorker;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::ContentEncoding;

/// Busca que diferencia maiúsculas, com a codificação descoberta pelo arquivo.
fn worker(text: &str) -> FindTextContentWorker {
    FindTextContentWorker::new(text, true, ContentEncoding::Automatic).unwrap()
}

#[test]
fn every_kind_of_line_break_counts() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let f = tmp.path().join("linhas.txt");
    fs::write(&f, "skip\rneedle-a\r\nneedle-b\nskip\nneedle-c").unwrap();
    let mut worker = worker("needle");
    let sum = worker.search_file(&f, &cancel).unwrap();
    assert_eq!(sum.matching_lines, 3);
    assert_eq!(
        sum.lines.iter().map(|l| l.line_number).collect::<Vec<_>>(),
        vec![2, 3, 5]
    );
    assert_eq!(
        sum.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        vec!["needle-a", "needle-b", "needle-c"]
    );
    assert!(!sum.preview_truncated);
}

#[test]
fn match_is_found_across_the_64_kib_block() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let boundary = tmp.path().join("boundary.txt");
    fs::write(&boundary, format!("{}ABCDEFGHIJKLMN", "x".repeat(65_530))).unwrap();
    let mut ov = worker("ABCDEFGHIJKLMN");
    let res = ov.search_file(&boundary, &cancel).unwrap();
    assert_eq!(res.matching_lines, 1);
    assert!(res.lines[0].text.contains("ABCDEFGHIJKLMN"));

    fs::write(&boundary, format!("{}áneedle", "x".repeat(65_535))).unwrap();
    let mut ov_u8 = worker("xáneedle");
    assert_eq!(
        ov_u8
            .search_file(&boundary, &cancel)
            .unwrap()
            .matching_lines,
        1
    );
}

#[test]
fn invalid_end_of_file_discards_earlier_matches() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let mut worker = worker("needle");
    let bad_eof = tmp.path().join("bad-eof.txt");
    let mut bytes = format!("needle\n{}", "x".repeat(65_536)).into_bytes();
    bytes.push(0xC3); // incomplete UTF-8 lead byte at EOF
    fs::write(&bad_eof, &bytes).unwrap();
    assert!(worker.search_file(&bad_eof, &cancel).is_err());

    let mut nul_eof = format!("needle\n{}", "x".repeat(65_536)).into_bytes();
    nul_eof.push(0);
    fs::write(&bad_eof, &nul_eof).unwrap();
    assert!(worker.search_file(&bad_eof, &cancel).is_err());
}

#[test]
fn previews_have_a_limit_and_the_count_does_not() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let mut worker = worker("needle");
    let many = tmp.path().join("many.txt");
    let content = (1..=250)
        .map(|i| format!("needle {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&many, content).unwrap();
    let capped = worker.search_file(&many, &cancel).unwrap();
    assert_eq!(capped.matching_lines, 250);
    assert_eq!(capped.lines.len(), 200);
    assert_eq!(capped.lines.last().unwrap().line_number, 200);
    assert!(capped.preview_truncated);
}

#[test]
fn long_line_becomes_an_excerpt_around_the_match() {
    let cancel = CancelToken::new();
    let mut worker = worker("needle");
    let around = format!("{}needle{}", "x".repeat(4000), "y".repeat(4000));
    let excerpt = worker.search_text(&around, &cancel).unwrap();
    assert_eq!(excerpt.matching_lines, 1);
    assert!(excerpt.lines[0].text.contains("needle"));
    assert!(excerpt.lines[0].text.chars().count() <= 512);
    assert!(excerpt.lines[0].text.starts_with('…'));
    assert!(excerpt.lines[0].text.ends_with('…'));
    assert!(excerpt.preview_truncated);
}

#[test]
fn line_over_the_text_limit_is_searched() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let mut worker = worker("needle");
    let huge = tmp.path().join("huge.txt");
    {
        let mut fh = File::create(&huge).unwrap();
        let block = vec![b'x'; 64 * 1024];
        let mut rem = 32_000_010usize;
        while rem > 0 {
            let n = rem.min(block.len());
            fh.write_all(&block[..n]).unwrap();
            rem -= n;
        }
        fh.write_all(b"needle-eof").unwrap();
    }
    let giant = worker.search_file(&huge, &cancel).unwrap();
    assert_eq!(giant.matching_lines, 1);
    assert_eq!(giant.lines[0].line_number, 1);
    assert!(giant.lines[0].text.contains("needle-eof"));
    assert!(giant.lines[0].text.chars().count() <= 512);
    assert!(giant.preview_truncated);
}

/// 'İ' minúsculo ocupa mais bytes do que maiúsculo, o que desloca os destaques.
#[test]
fn unicode_case_folding_keeps_the_highlights() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let p_uni = tmp.path().join("unicode.txt");
    fs::write(&p_uni, "İstanbul İZMİR Ação 🚀 AÇÃO teste\n").unwrap();
    let mut w_uni = FindTextContentWorker::new("ação", false, ContentEncoding::Automatic).unwrap();
    let res_uni = w_uni.search_file(&p_uni, &cancel).unwrap();
    assert_eq!(res_uni.matching_lines, 1);
    let line = &res_uni.lines[0];
    assert_eq!(line.matches.len(), 2);
    assert_eq!(&line.text[line.matches[0].0..line.matches[0].1], "Ação");
    assert_eq!(&line.text[line.matches[1].0..line.matches[1].1], "AÇÃO");
}

#[test]
fn excerpt_of_an_accented_line_keeps_valid_offsets() {
    let cancel = CancelToken::new();
    let prefix = "áéíóú".repeat(200);
    let suffix = "çãõ".repeat(200);
    let long_line = format!("{prefix}ALVO_1 e alvo_2{suffix}");
    let mut w_long = FindTextContentWorker::new("alvo", false, ContentEncoding::Automatic).unwrap();
    let res_long = w_long.search_text(&long_line, &cancel).unwrap();
    assert_eq!(res_long.matching_lines, 1);
    let l0 = &res_long.lines[0];
    assert!(l0.text.starts_with('…') && l0.text.ends_with('…'));
    assert_eq!(l0.matches.len(), 2);
    assert_eq!(&l0.text[l0.matches[0].0..l0.matches[0].1], "ALVO");
    assert_eq!(&l0.text[l0.matches[1].0..l0.matches[1].1], "alvo");
}

#[test]
fn whole_word_is_checked_across_blocks() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let p_word = tmp.path().join("whole_word.txt");
    fs::write(
        &p_word,
        format!("anotação sem acerto\n{}nota", "x".repeat(65_530)),
    )
    .unwrap();
    let mut w_exact =
        FindTextContentWorker::with_options("nota", false, true, ContentEncoding::Automatic)
            .unwrap();
    let r_exact = w_exact.search_file(&p_word, &cancel).unwrap();
    assert_eq!(r_exact.matching_lines, 0);

    let p_word_hit = tmp.path().join("whole_word_hit.txt");
    fs::write(&p_word_hit, format!("{} nota", "y".repeat(65_531))).unwrap();
    let r_hit = w_exact.search_file(&p_word_hit, &cancel).unwrap();
    assert_eq!(r_hit.matching_lines, 1);
}

/// O acento aparece depois dos 8 KiB usados para descobrir a codificação.
#[test]
fn flexible_encoding_accepts_late_latin1_but_not_nul() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let p_latin = tmp.path().join("latin1_tardio.txt");
    let (encoded_tail, _, _) = encoding_rs::WINDOWS_1252.encode("linha final com notificação");
    let mut mixed_bytes = vec![b'a'; 10_000];
    mixed_bytes.push(b'\n');
    mixed_bytes.extend_from_slice(&encoded_tail);
    fs::write(&p_latin, &mixed_bytes).unwrap();

    // Em Automatic estrito deve falhar como UTF-8 inválido; em AutoUtf8OrLatin1 deve encontrar!
    let mut w_strict =
        FindTextContentWorker::new("notificação", false, ContentEncoding::Automatic).unwrap();
    assert!(w_strict.search_file(&p_latin, &cancel).is_err());

    let mut w_flex =
        FindTextContentWorker::new("notificação", false, ContentEncoding::AutoUtf8OrLatin1)
            .unwrap();
    let flex_res = w_flex.search_file(&p_latin, &cancel).unwrap();
    assert_eq!(flex_res.matching_lines, 1);
    assert_eq!(flex_res.lines[0].line_number, 2);

    let p_bin_nul = tmp.path().join("nul_bin.txt");
    fs::write(
        &p_bin_nul,
        "texto antes\x00texto depois notificação".as_bytes(),
    )
    .unwrap();
    assert!(w_flex.search_file(&p_bin_nul, &cancel).is_err());
}
