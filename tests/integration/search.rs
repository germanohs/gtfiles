//! Pesquisa em pastas: filtros combinados, binários ignorados e arquivos grandes lidos em blocos.
use std::fs;
use tempfile::TempDir;

use crate::common::{create_zip_package, symlink};
use gt_files::app::search_service::FileSearchService;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{
    CompiledSearchQuery, ContentEncoding, ContentSearchMode, SearchRequest,
};

#[test]
fn name_content_and_subfolder_filters_combine() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let nested = root.join("nested");
    fs::create_dir_all(&nested).unwrap();

    fs::write(
        root.join("NF-2025.xml"),
        "<nota>NF-123456 fornecedor ativo</nota>",
    )
    .unwrap();
    fs::write(
        root.join("cancelada.xml"),
        "<nota>NF-123456 fornecedor cancelada</nota>",
    )
    .unwrap();
    fs::write(root.join("outro.txt"), "NF-123456 fornecedor ativo").unwrap();
    fs::write(
        nested.join("NF-2026.xml"),
        "<nota>NF-654321 fornecedor ativo</nota>",
    )
    .unwrap();
    fs::write(
        root.join(".oculto.xml"),
        "<nota>NF-123456 fornecedor ativo</nota>",
    )
    .unwrap();

    // Circular symlink must be skipped safely!
    symlink(root, root.join("loop-link")).unwrap();

    let req = SearchRequest {
        name_query: "*.xml".into(),
        contents_query: "fornecedor NOT cancelada".into(),
        contents_mode: ContentSearchMode::Boolean,
        content_workers: 4,
        ..Default::default()
    };
    let local = FileSearchService::search::<fn(_)>(root, &req, CancelToken::new(), None).unwrap();
    assert_eq!(local.files.len(), 1);
    assert_eq!(local.files[0].name, "NF-2025.xml");
    assert_eq!(local.errors, 0);

    let rec = FileSearchService::search::<fn(_)>(
        root,
        &SearchRequest {
            search_subfolders: true,
            ..req.clone()
        },
        CancelToken::new(),
        None,
    )
    .unwrap();
    assert_eq!(rec.files.len(), 2);
}

#[test]
fn literal_search_numbers_the_lines() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("literal.txt"),
        "primeira\r\nNF-[0-9]{6} literal\r\nNF-[0-9]{6} repetida\n",
    )
    .unwrap();
    let lit = FileSearchService::search::<fn(_)>(
        root,
        &SearchRequest {
            name_query: "literal.txt".into(),
            contents_query: "NF-[0-9]{6}".into(),
            contents_mode: ContentSearchMode::Literal,
            content_workers: 2,
            ..Default::default()
        },
        CancelToken::new(),
        None,
    )
    .unwrap();
    assert_eq!(lit.files.len(), 1);
    assert_eq!(lit.matching_lines, 2);
    let cm = lit.files[0].content_matches.as_ref().unwrap();
    assert_eq!(cm.lines[0].line_number, 2);
    assert_eq!(cm.lines[1].line_number, 3);
}

#[test]
fn regex_search_skips_binaries_and_reads_documents() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    fs::write(
        root.join("nota.txt"),
        "Linha 1: NF-123456\nLinha 2: aprovada NF-654321\n",
    )
    .unwrap();
    fs::write(root.join("imagem.png"), b"\x89PNG\r\n\x1a\nNF-123456\x00").unwrap();
    fs::write(root.join("lib.so"), b"\x7fELFNF-123456\x00").unwrap();
    fs::write(
        root.join("desconhecido.rawtext"),
        b"dados\x00\x01\x02NF-123456",
    )
    .unwrap();

    let p_docx = root.join("contrato.docx");
    create_zip_package(
        &p_docx,
        &[(
            "word/document.xml",
            "<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body><w:p><w:r><w:t>Documento com NF-999999</w:t></w:r></w:p></w:body></w:document>",
        )],
    );

    // Regex gera prévia destacada e conta binários ignorados sem inflar errors
    let re_res = FileSearchService::search::<fn(_)>(
        root,
        &SearchRequest {
            contents_query: r"NF-[0-9]{6}".into(),
            contents_mode: ContentSearchMode::RegularExpression,
            search_documents: true,
            ..Default::default()
        },
        CancelToken::new(),
        None,
    )
    .unwrap();
    assert_eq!(re_res.errors, 0);
    assert!(re_res.skipped_binary >= 3);
    assert_eq!(re_res.files.len(), 2); // nota.txt + contrato.docx
    let txt_hit = re_res.files.iter().find(|f| f.name == "nota.txt").unwrap();
    let summary = txt_hit.content_matches.as_ref().unwrap();
    assert_eq!(summary.matching_lines, 2);
    assert_eq!(
        &summary.lines[0].text[summary.lines[0].matches[0].0..summary.lines[0].matches[0].1],
        "NF-123456"
    );
}

#[test]
fn boolean_search_highlights_the_positive_terms() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("nota.txt"),
        "Linha 1: NF-123456\nLinha 2: aprovada NF-654321\n",
    )
    .unwrap();
    let bool_res = FileSearchService::search::<fn(_)>(
        root,
        &SearchRequest {
            name_query: "*.txt, *.*".into(),
            contents_query: "aprovada AND NF-654321".into(),
            contents_mode: ContentSearchMode::Boolean,
            ..Default::default()
        },
        CancelToken::new(),
        None,
    )
    .unwrap();
    assert_eq!(bool_res.files.len(), 1);
    let bsum = bool_res.files[0].content_matches.as_ref().unwrap();
    assert_eq!(bsum.lines[0].line_number, 2);
    assert!(!bsum.lines[0].matches.is_empty());
}

#[test]
fn boolean_and_regex_search_large_file_in_line_blocks() {
    let tmp = TempDir::new().unwrap();
    // Uns 2,2 MB em CRLF: `alfa` e `beta` caem em blocos de 1 MiB diferentes.
    let mut text = String::from("alfa inicio\r\n");
    text.push_str(&"linha comum de texto\r\n".repeat(100_000));
    text.push_str("beta fim\n");
    fs::write(tmp.path().join("grande.log"), &text).unwrap();
    for (query, mode, expected) in [
        ("alfa AND beta", ContentSearchMode::Boolean, 1),
        ("alfa AND NOT beta", ContentSearchMode::Boolean, 0),
        ("alfa AND NOT gama", ContentSearchMode::Boolean, 1),
        ("gama OR delta OR beta", ContentSearchMode::Boolean, 1),
        ("^beta", ContentSearchMode::RegularExpression, 1),
        ("^fim", ContentSearchMode::RegularExpression, 0),
        (r"inicio\s+linha", ContentSearchMode::RegularExpression, 1),
    ] {
        let req = SearchRequest {
            contents_query: query.into(),
            contents_mode: mode,
            content_workers: 2,
            ..Default::default()
        };
        let res =
            FileSearchService::search::<fn(_)>(tmp.path(), &req, CancelToken::new(), None).unwrap();
        assert_eq!((res.errors, res.files.len()), (0, expected), "{query}");
        // O arquivo inteiro na memória é a referência de acerto e de prévia.
        let whole = CompiledSearchQuery::compile(&req).unwrap();
        assert_eq!(
            usize::from(whole.matches_content(&text)),
            expected,
            "{query}"
        );
        if let Some(hit) = res.files.first() {
            assert_eq!(
                hit.content_matches,
                whole.extract_content_preview(&text),
                "{query}"
            );
        }
    }
}

#[test]
fn content_search_over_text_limit_searches_instead_of_failing() {
    let tmp = TempDir::new().unwrap();
    // Acima de MAX_TEXT_CHARACTERS a booleana e a regex multilinha contavam erro sem pesquisar.
    let mut text = String::from("alfa\n");
    text.push_str(
        &"linha comum de texto\n".repeat(gt_files::app::content_reader::MAX_TEXT_CHARACTERS / 20),
    );
    text.push_str("beta\n");
    fs::write(tmp.path().join("enorme.log"), &text).unwrap();
    for (query, mode) in [
        ("alfa AND beta", ContentSearchMode::Boolean),
        (r"texto\s+beta", ContentSearchMode::RegularExpression),
    ] {
        let req = SearchRequest {
            contents_query: query.into(),
            contents_mode: mode,
            content_workers: 2,
            ..Default::default()
        };
        let res =
            FileSearchService::search::<fn(_)>(tmp.path(), &req, CancelToken::new(), None).unwrap();
        assert_eq!((res.errors, res.files.len()), (0, 1), "{query}");
    }
}

#[test]
fn multiline_regex_limit_counts_characters_not_utf8_bytes() {
    let tmp = TempDir::new().unwrap();
    // 16,5 M caracteres Latin-1 viram 33 MB em UTF-8: o bloco não pode cortar na quebra.
    let mut bytes = vec![0xE9u8; 15_000_000];
    bytes.extend_from_slice(b"fim\ninicio");
    bytes.extend(std::iter::repeat_n(0xE9u8, 1_500_000));
    fs::write(tmp.path().join("latin1.log"), &bytes).unwrap();
    let req = SearchRequest {
        contents_query: r"fim\s+inicio".into(),
        contents_mode: ContentSearchMode::RegularExpression,
        content_encoding: ContentEncoding::AutoUtf8OrLatin1,
        content_workers: 1,
        ..Default::default()
    };
    let res =
        FileSearchService::search::<fn(_)>(tmp.path(), &req, CancelToken::new(), None).unwrap();
    assert_eq!((res.errors, res.files.len()), (0, 1));
}

#[test]
fn streaming_regex_matches_whole_text_with_mixed_newlines() {
    let temp = tempfile::tempdir().unwrap();
    let mut text = String::new();
    for i in 0..85000 {
        text.push_str(if i % 217 == 0 {
            "x[123] é\r\n"
        } else {
            "abc texto teste\r\n"
        });
        if i % 129 == 0 {
            text.push_str("foo\rbar\n")
        }
    }
    fs::write(temp.path().join("large.p"), &text).unwrap();
    for pattern in [r"x\[[0-9]+\]", r"foo\rbar", r"^abc", r"texto.*teste"] {
        let req = SearchRequest {
            contents_query: pattern.into(),
            contents_mode: ContentSearchMode::RegularExpression,
            content_workers: 2,
            ..Default::default()
        };
        let query = CompiledSearchQuery::compile(&req).unwrap();
        let r = FileSearchService::search::<fn(_)>(temp.path(), &req, CancelToken::new(), None)
            .unwrap();
        assert_eq!(r.errors, 0);
        assert_eq!(r.files.len(), usize::from(query.matches_content(&text)));
        if !r.files.is_empty() {
            assert_eq!(
                r.files[0].content_matches,
                query.extract_content_preview(&text)
            )
        }
    }
}
