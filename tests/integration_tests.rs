use flate2::Compression;
use flate2::write::DeflateEncoder;
use gt_files::app::archive::{CompressionFormat, CompressionOptions, SevenZipIntegration};
use gt_files::app::content_reader::{ContentReadError, TextContentReader, is_document_path};
use gt_files::app::file_operations::{
    CopyConflictMode, FileOperationService, PlannedFile, capture_destination_file,
    copy_planned_file, detect_paste_conflicts, safe_rename,
};
use gt_files::app::find_text_worker::FindTextContentWorker;
use gt_files::app::folder_stats::{FolderScanState, FolderStatisticsService};
use gt_files::app::search_service::{
    FileSearchService, export_directory_tree, export_search_results,
};
use gt_files::core::binary_filter::{
    KNOWN_BINARY_EXTENSIONS, count_disallowed_utf8_controls, has_binary_magic,
    is_known_binary_extension, is_skippable_binary_extension,
};
use gt_files::core::file_snapshot::FileSnapshot;
use gt_files::core::matcher::FileSearchMatcher;
use gt_files::core::models::{ExplorerItem, Place, SortColumn, sort_items, sort_places_ci};
use gt_files::core::network_models::{
    NetworkBookmark, NetworkConnectRequest, NetworkProtocol, parse_network_uri,
};
use gt_files::core::operation_progress::{
    CancelToken, OperationMetrics, OperationPhase, OperationReporter,
};
use gt_files::core::paths::{expand_user_path_with_home, parse_uri_list, paths_to_uri_list};
use gt_files::core::search_query::{
    CompiledSearchQuery, ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode,
    SearchRequest,
};
use gt_files::core::settings::{
    DEFAULT_FILE_ROW_HEIGHT, ExplorerSettings, OperationProfile, ThemeMode,
};
use gt_files::platform::copier::NativeCopier;
#[cfg(target_os = "linux")]
use gt_files::platform::linux::storage_parsers::{
    parse_lsblk_json, parse_udisks_mount_output, parse_udisks_unlock_output,
};
use gt_files::platform::storage::{list_storage_volumes, storage_state_signature};

fn expand_user_path(raw: &str) -> PathBuf {
    expand_user_path_with_home(raw, &gt_files::platform::paths::home_dir())
}
use jiff::Timestamp;
use jiff::civil::Date;
use rawzip::{CompressionMethod, ZipArchiveWriter};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// No Windows o link precisa saber se aponta para pasta ou para arquivo.
#[cfg(windows)]
fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    if target.as_ref().is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(unix)]
fn set_read_only(path: &Path, read_only: bool) {
    let mode = if read_only { 0o444 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(windows)]
fn set_read_only(path: &Path, read_only: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions).unwrap();
}

fn sha256_file(path: &Path) -> Vec<u8> {
    let data = fs::read(path).expect("read file for sha256");
    Sha256::digest(&data).to_vec()
}

fn create_zip_package(path: &Path, parts: &[(&str, &str)]) {
    let file = File::create(path).expect("create zip");
    let mut archive = ZipArchiveWriter::new(file);
    for (name, xml) in parts {
        let (mut entry, config) = archive
            .new_file(*name)
            .compression_method(CompressionMethod::DEFLATE)
            .start()
            .expect("start entry");
        let encoder = DeflateEncoder::new(&mut entry, Compression::default());
        let mut writer = config.wrap(encoder);
        writer.write_all(xml.as_bytes()).expect("write xml");
        let (encoder, descriptor) = writer.finish().expect("finish wrapper");
        encoder.finish().expect("finish deflate");
        entry.finish(descriptor).expect("finish entry");
    }
    archive.finish().expect("finish zip");
}

fn create_minimal_pdf(path: &Path, text: &str) {
    let content = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = vec![0usize];
    for (idx, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{}\nendobj\n", idx + 1, obj));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()));
    for off in offsets.iter().skip(1) {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len()
    ));
    fs::write(path, out.as_bytes()).expect("write pdf");
}

#[test]
fn test_matcher_wildcards_alternatives_and_escapes() {
    let cases = [
        ("arq123.i", "arq*.i", true),
        ("arq123.ini", "arq*.i", false),
        ("arq.i.bak", "arq.i*", true),
        ("arq123.i", "arq.i*", false),
        ("meu.i123", "*.i*", true),
        ("meu.pdf", "*.i*", false),
        ("arquivo", "*.i*", false),
        ("aa.i", "*.i", true),
        ("bb.i", r"\*.i", true),
        ("aa.ico", "*.i", false),
        ("config.ini", "*.i", false),
        ("Relatorio-Final.PDF", "relatorio", true),
        ("a1.txt", "a?.txt", true),
        ("a12.txt", "a?.txt", false),
        ("programa.p", "*.p; .p*", true),
        ("programa.pg", "*.p; .p*", true),
        ("programa.prg", "*.p; .p*", true),
        ("programa.txt", "*.p; .p*", false),
        ("programa.p", "*.p", true),
        ("programa.pg", "*.p", false),
        ("programa.p", ".p*", true),
        ("programa.pg", ".p*", true),
        ("programa.prg", ".p*", true),
        ("programa", ".p*", false),
        ("programa.p", r".p\*", true),
        ("programa.pg", r".p\*", true),
        ("programa.p", r"\*.p\*", true),
        ("nota.XML", " ; *.p ;; *.xml; ; ", true),
        ("programa.txt", " ; ;; ; ", true),
        ("programa", ";;", true),
        ("relatorio-2026.txt", "Nota; relatorio", true),
        ("arquivo.txt", "Nota; relatorio", false),
        ("programa.pg", r".p\?", true),
        ("programa.p", r".p\?", false),
        ("programa.prg", r".p\?", false),
        ("NF1.xml", r"NF\?\*.xml", true),
        ("NF12.xml", r"NF\?\*.xml", true),
        ("NF.xml", r"NF\?\*.xml", false),
    ];

    for (name, pattern, expected) in cases {
        assert_eq!(
            FileSearchMatcher::is_match(name, Some(pattern)),
            expected,
            "is_match({name:?}, {pattern:?})"
        );
        let compiled = FileSearchMatcher::compile(Some(pattern), false);
        assert_eq!(
            compiled.matches(name),
            expected,
            "compiled({name:?}, {pattern:?})"
        );
    }

    let case_sensitive = FileSearchMatcher::compile(Some("*.P; .PR*"), true);
    assert!(case_sensitive.matches("programa.P"));
    assert!(case_sensitive.matches("programa.PRG"));
    assert!(!case_sensitive.matches("programa.p"));
    assert!(!case_sensitive.matches("programa.prg"));

    // Backslash before normal chars remains literal.
    let literal_slash = FileSearchMatcher::compile(Some(r"prefixo\nome"), false);
    assert!(literal_slash.matches(r"prefixo\nome.txt"));
    assert!(!literal_slash.matches("prefixonome.txt"));
}

#[test]
fn test_compiled_search_query_boolean_regex_literal_and_dates() {
    let defaults = SearchRequest::default();
    assert_eq!(defaults.contents_mode, ContentSearchMode::Literal);
    assert_eq!(defaults.content_encoding, ContentEncoding::Automatic);
    assert!((1..=32).contains(&defaults.content_workers));
    assert!(!defaults.has_criteria());

    // Literal preserves operators, regex chars, spaces, and ordinal semantics.
    let lit = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: "Nota AND Fiscal".into(),
        ..Default::default()
    })
    .unwrap();
    assert!(lit.is_literal_content());
    assert!(lit.matches_content("texto: NOTA AND FISCAL"));
    assert!(!lit.matches_content("Nota Fiscal"));

    let lit_unicode = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: "café".into(),
        ..Default::default()
    })
    .unwrap();
    assert!(!lit_unicode.matches_content("cafe\u{0301}"));

    // Reject multiline & >32768 char literal.
    assert!(
        CompiledSearchQuery::compile(&SearchRequest {
            contents_query: "a\nb".into(),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        CompiledSearchQuery::compile(&SearchRequest {
            contents_query: "a".repeat(32_769),
            ..Default::default()
        })
        .is_err()
    );

    // Boolean precedence: NOT > AND (explicit & implicit) > OR, quotes, escapes, wildcards in names only.
    let q_prec = CompiledSearchQuery::compile(&SearchRequest {
        name_query: "Nota OR Fatura AND NOT Cancelada".into(),
        name_mode: FileNameSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_prec.matches_name("Nota Cancelada.xml"));
    assert!(q_prec.matches_name("Fatura.xml"));
    assert!(!q_prec.matches_name("Fatura Cancelada.xml"));

    let q_group = CompiledSearchQuery::compile(&SearchRequest {
        name_query: "(Nota OR Fatura) AND NOT Cancelada".into(),
        name_mode: FileNameSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_group.matches_name("Fatura.xml"));
    assert!(!q_group.matches_name("Nota Cancelada.xml"));

    let q_quote = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: r#""valor \"especial\"" AND NOT "excluído""#.into(),
        contents_mode: ContentSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_quote.matches_content("O valor \"especial\" existe"));
    assert!(!q_quote.matches_content("O valor \"especial\" foi excluído"));

    // Semicolon inside a Boolean term is NOT split as wildcard alternatives.
    let q_semi = CompiledSearchQuery::compile(&SearchRequest {
        name_query: "*.p;*.prg".into(),
        name_mode: FileNameSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_semi.matches_name("a.p;b.prg"));
    assert!(!q_semi.matches_name("a.p"));

    // Operadores só em maiúsculas: "not" e "or" minúsculos são termos comuns.
    let q_lower = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: "not found".into(),
        contents_mode: ContentSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_lower.matches_content("it was not found"));
    assert!(!q_lower.matches_content("it was found"));
    let q_or = CompiledSearchQuery::compile(&SearchRequest {
        name_query: "or".into(),
        name_mode: FileNameSearchMode::Boolean,
        ..Default::default()
    })
    .unwrap();
    assert!(q_or.matches_name("ordem.txt"));
    assert!(!q_or.matches_name("nota.txt"));

    // Invalid boolean queries rejected.
    for bad in [
        "AND Nota",
        "Nota OR",
        "Nota AND",
        "NOT",
        "()",
        "(Nota OR Fiscal",
        "Nota)",
        "\"Nota",
        "\"\"",
        "Nota OR OR Fiscal",
    ] {
        assert!(
            CompiledSearchQuery::compile(&SearchRequest {
                name_query: bad.into(),
                name_mode: FileNameSearchMode::Boolean,
                ..Default::default()
            })
            .is_err(),
            "should reject {bad:?}"
        );
    }

    // Excessive nesting rejected.
    let deep = format!("{}Nota{}", "(".repeat(65), ")".repeat(65));
    assert!(
        CompiledSearchQuery::compile(&SearchRequest {
            name_query: deep,
            name_mode: FileNameSearchMode::Boolean,
            ..Default::default()
        })
        .is_err()
    );

    // Rust linear-time regex handles pathological (a+)+$ instantly without ReDoS!
    let evil_re = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: "(a+)+$".into(),
        contents_mode: ContentSearchMode::RegularExpression,
        ..Default::default()
    })
    .unwrap();
    let t0 = Instant::now();
    assert!(!evil_re.matches_content(&format!("{}!", "a".repeat(10_000))));
    assert!(t0.elapsed() < Duration::from_millis(100));

    // `^` e `$` valem por linha no conteúdo, também com quebras CRLF.
    let line_re = CompiledSearchQuery::compile(&SearchRequest {
        contents_query: "^import .*;$".into(),
        contents_mode: ContentSearchMode::RegularExpression,
        ..Default::default()
    })
    .unwrap();
    assert!(line_re.matches_content("package a;\r\nimport java.util.List;\r\nclass A {}"));
    assert!(!line_re.matches_content("// import java.util.List;"));

    // Dates inclusive & inverted rejection.
    let d1 = Date::constant(2025, 1, 1);
    let d2 = Date::constant(2025, 12, 31);
    let range = DateRange::new(Some(d1), Some(d2));
    assert!(range.matches_date(d1));
    assert!(range.matches_date(d2));
    assert!(!range.matches_date(Date::constant(2024, 12, 31)));
    assert!(!range.matches_date(Date::constant(2026, 1, 1)));
    assert!(
        DateRange::new(Some(d2), Some(d1))
            .validate("modificação")
            .is_err()
    );
}

#[test]
fn test_content_reader_encodings_ooxml_dtd_and_pdf() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();

    // UTF-8, UTF-8 BOM, UTF-16LE, UTF-16BE, UTF-32LE, UTF-32BE
    let expected = "Nota fiscal: ação, fornecedor 😀 e contrato 2026.\r\nLinha dois.";
    let p_utf8 = tmp.path().join("utf8.txt");
    fs::write(&p_utf8, expected.as_bytes()).unwrap();
    assert_eq!(
        TextContentReader::read(&p_utf8, false, ContentEncoding::Automatic, &cancel).unwrap(),
        expected
    );

    let p_utf8_bom = tmp.path().join("utf8-bom.txt");
    let mut b = vec![0xEF, 0xBB, 0xBF];
    b.extend_from_slice(expected.as_bytes());
    fs::write(&p_utf8_bom, b).unwrap();
    assert_eq!(
        TextContentReader::read(&p_utf8_bom, false, ContentEncoding::Windows1252, &cancel).unwrap(),
        expected
    );

    let p_utf16le = tmp.path().join("u16le.txt");
    let mut b16 = vec![0xFF, 0xFE];
    for u in expected.encode_utf16() {
        b16.extend_from_slice(&u.to_le_bytes());
    }
    fs::write(&p_utf16le, b16).unwrap();
    assert_eq!(
        TextContentReader::read(&p_utf16le, false, ContentEncoding::Automatic, &cancel).unwrap(),
        expected
    );

    let p_utf32be = tmp.path().join("u32be.txt");
    let mut b32 = vec![0x00, 0x00, 0xFE, 0xFF];
    for ch in expected.chars() {
        b32.extend_from_slice(&(ch as u32).to_be_bytes());
    }
    fs::write(&p_utf32be, b32).unwrap();
    assert_eq!(
        TextContentReader::read(&p_utf32be, false, ContentEncoding::Automatic, &cancel).unwrap(),
        expected
    );

    // XML declared Windows-1252
    let p_xml = tmp.path().join("ansi.xml");
    let (encoded, _, _) = encoding_rs::WINDOWS_1252
        .encode("<?xml version='1.0' encoding='windows-1252'?><nota>ação e café</nota>");
    fs::write(&p_xml, &*encoded).unwrap();
    assert_eq!(
        TextContentReader::read(&p_xml, false, ContentEncoding::Automatic, &cancel).unwrap(),
        "<?xml version='1.0' encoding='windows-1252'?><nota>ação e café</nota>"
    );

    // Unknown XML encoding fails explicitly
    let p_bad_xml = tmp.path().join("bad.xml");
    fs::write(
        &p_bad_xml,
        "<?xml version='1.0' encoding='nao-existe'?><a/>",
    )
    .unwrap();
    assert!(matches!(
        TextContentReader::read(&p_bad_xml, false, ContentEncoding::Automatic, &cancel),
        Err(ContentReadError::NotSupported(_))
    ));

    // Binary / invalid UTF-8 rejected
    let p_bin = tmp.path().join("bin.dat");
    fs::write(&p_bin, [0u8, 1, 2, 0, 65, 66]).unwrap();
    assert!(matches!(
        TextContentReader::read(&p_bin, false, ContentEncoding::Automatic, &cancel),
        Err(ContentReadError::BinaryFile)
    ));
    let p_bad_u8 = tmp.path().join("bad-utf8.dat");
    fs::write(&p_bad_u8, [0xC3u8, 0x28]).unwrap();
    assert!(matches!(
        TextContentReader::read(&p_bad_u8, false, ContentEncoding::Automatic, &cancel),
        Err(ContentReadError::InvalidEncoding)
    ));

    // DOCX extraction + metadata/style exclusion + Strict OOXML + DTD rejection
    let p_docx = tmp.path().join("contrato.docx");
    create_zip_package(
        &p_docx,
        &[
            (
                "word/document.xml",
                "<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body><w:p><w:r><w:t>contra</w:t></w:r><w:r><w:t>to</w:t></w:r></w:p><w:p><w:r><w:t>fornecedor &amp; parceiro &#x20AC;</w:t></w:r><w:tab/><w:r><w:t>ação</w:t></w:r></w:p></w:body></w:document>",
            ),
            (
                "word/header1.xml",
                "<w:hdr xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:p><w:r><w:t>Cabeçalho real</w:t></w:r></w:p></w:hdr>",
            ),
            (
                "docProps/core.xml",
                "<properties><title>METADADO_NAO_PESQUISAR</title></properties>",
            ),
            (
                "word/styles.xml",
                "<w:styles xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:t>ESTILO_NAO_PESQUISAR</w:t></w:styles>",
            ),
        ],
    );
    assert!(is_document_path(&p_docx));
    assert!(TextContentReader::read(&p_docx, false, ContentEncoding::Automatic, &cancel).is_err());
    let word = TextContentReader::read(&p_docx, true, ContentEncoding::Automatic, &cancel).unwrap();
    assert!(word.contains("contrato\n"));
    assert!(word.contains("fornecedor & parceiro €\tação"));
    assert!(word.contains("Cabeçalho real"));
    assert!(!word.contains("METADADO_NAO_PESQUISAR"));
    assert!(!word.contains("ESTILO_NAO_PESQUISAR"));

    // XLSX shared strings + inlineStr + calculated values + phonetic/formula exclusion
    let p_xlsx = tmp.path().join("planilha.xlsx");
    create_zip_package(
        &p_xlsx,
        &[
            (
                "xl/sharedStrings.xml",
                "<sst xmlns='http://schemas.openxmlformats.org/spreadsheetml/2006/main'><si><r><t>Forne</t></r><r><t>cedor</t></r><rPh sb='0' eb='3'><t>FONETICA</t></rPh></si><si><t>NAO_USADO</t></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<worksheet xmlns='http://schemas.openxmlformats.org/spreadsheetml/2006/main'><sheetData><row r='1'><c r='A1' t='s'><v>0</v></c><c r='B1' t='inlineStr'><is><r><t>con</t></r><r><t>trato</t></r></is></c><c r='C1'><f>FORMULA</f><v>2026</v></c><c r='D1' t='str'><v>resultado</v></c></row></sheetData></worksheet>",
            ),
        ],
    );
    let excel =
        TextContentReader::read(&p_xlsx, true, ContentEncoding::Automatic, &cancel).unwrap();
    assert!(excel.contains("Fornecedor\tcontrato\t2026\tresultado"));
    assert!(!excel.contains("FONETICA"));
    assert!(!excel.contains("FORMULA"));
    assert!(!excel.contains("NAO_USADO"));

    // PPTX numeric slide ordering (slide2 before slide10) + presenter notes
    let p_pptx = tmp.path().join("slides.pptx");
    create_zip_package(
        &p_pptx,
        &[
            (
                "ppt/slides/slide10.xml",
                "<p:sld xmlns:p='http://schemas.openxmlformats.org/presentationml/2006/main' xmlns:a='http://schemas.openxmlformats.org/drawingml/2006/main'><a:p><a:r><a:t>décimo</a:t></a:r></a:p></p:sld>",
            ),
            (
                "ppt/slides/slide2.xml",
                "<p:sld xmlns:p='http://schemas.openxmlformats.org/presentationml/2006/main' xmlns:a='http://schemas.openxmlformats.org/drawingml/2006/main'><a:p><a:r><a:t>segundo</a:t></a:r></a:p></p:sld>",
            ),
            (
                "ppt/notesSlides/notesSlide1.xml",
                "<p:notes xmlns:p='http://schemas.openxmlformats.org/presentationml/2006/main' xmlns:a='http://schemas.openxmlformats.org/drawingml/2006/main'><a:p><a:r><a:t>nota apresentador</a:t></a:r></a:p></p:notes>",
            ),
        ],
    );
    let ppt = TextContentReader::read(&p_pptx, true, ContentEncoding::Automatic, &cancel).unwrap();
    assert!(ppt.find("segundo").unwrap() < ppt.find("décimo").unwrap());
    assert!(ppt.contains("nota apresentador"));

    // DTD / XXE prohibited
    let p_dtd = tmp.path().join("dtd.docx");
    create_zip_package(
        &p_dtd,
        &[(
            "word/document.xml",
            "<!DOCTYPE doc [<!ENTITY x SYSTEM 'file:///etc/passwd'>]><doc>&x;</doc>",
        )],
    );
    assert!(matches!(
        TextContentReader::read(&p_dtd, true, ContentEncoding::Automatic, &cancel),
        Err(ContentReadError::InvalidData(_))
    ));

    // Real PDF extraction via pdftotext (opcional no Windows e no macOS)
    if !cfg!(target_os = "linux")
        && std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .is_err()
    {
        return;
    }
    let p_pdf = tmp.path().join("nota.pdf");
    create_minimal_pdf(&p_pdf, "GTSEARCHPDF2026 fornecedor");
    let pdf_text =
        TextContentReader::read(&p_pdf, true, ContentEncoding::Automatic, &cancel).unwrap();
    assert!(pdf_text.contains("GTSEARCHPDF2026"));
}

#[test]
fn test_find_text_worker_streaming_boundaries_eof_and_previews() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();

    // CR, LF, CRLF, no trailing newline
    let f = tmp.path().join("linhas.txt");
    fs::write(&f, "skip\rneedle-a\r\nneedle-b\nskip\nneedle-c").unwrap();
    let mut worker =
        FindTextContentWorker::new("needle", true, ContentEncoding::Automatic).unwrap();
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

    // Match crossing 64 KiB boundary + multi-byte UTF-8 crossing 64 KiB boundary
    let boundary = tmp.path().join("boundary.txt");
    fs::write(&boundary, format!("{}ABCDEFGHIJKLMN", "x".repeat(65_530))).unwrap();
    let mut ov =
        FindTextContentWorker::new("ABCDEFGHIJKLMN", true, ContentEncoding::Automatic).unwrap();
    let res = ov.search_file(&boundary, &cancel).unwrap();
    assert_eq!(res.matching_lines, 1);
    assert!(res.lines[0].text.contains("ABCDEFGHIJKLMN"));

    fs::write(&boundary, format!("{}áneedle", "x".repeat(65_535))).unwrap();
    let mut ov_u8 =
        FindTextContentWorker::new("xáneedle", true, ContentEncoding::Automatic).unwrap();
    assert_eq!(
        ov_u8
            .search_file(&boundary, &cancel)
            .unwrap()
            .matching_lines,
        1
    );

    // Invalid UTF-8 / NUL at EOF invalidates earlier matches
    let bad_eof = tmp.path().join("bad-eof.txt");
    let mut bytes = format!("needle\n{}", "x".repeat(65_536)).into_bytes();
    bytes.push(0xC3); // incomplete UTF-8 lead byte at EOF
    fs::write(&bad_eof, &bytes).unwrap();
    assert!(worker.search_file(&bad_eof, &cancel).is_err());

    let mut nul_eof = format!("needle\n{}", "x".repeat(65_536)).into_bytes();
    nul_eof.push(0);
    fs::write(&bad_eof, &nul_eof).unwrap();
    assert!(worker.search_file(&bad_eof, &cancel).is_err());

    // 250 matching lines -> counts all 250, keeps max 200 previews, marks truncated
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

    // Long line excerpt <= 512 chars with leading and trailing ellipsis
    let around = format!("{}needle{}", "x".repeat(4000), "y".repeat(4000));
    let excerpt = worker.search_text(&around, &cancel).unwrap();
    assert_eq!(excerpt.matching_lines, 1);
    assert!(excerpt.lines[0].text.contains("needle"));
    assert!(excerpt.lines[0].text.chars().count() <= 512);
    assert!(excerpt.lines[0].text.starts_with('…'));
    assert!(excerpt.lines[0].text.ends_with('…'));
    assert!(excerpt.preview_truncated);

    // >32 million character single line (bypasses 32M whole-file limit!)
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

#[test]
fn test_file_search_service_end_to_end() {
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

    // Literal search returns numbered line previews.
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
fn test_file_operations_two_stage_barrier_sha256_conflicts_and_delete() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("source");
    let dst = tmp.path().join("target");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&dst).unwrap();

    // Build tree with 60 files + empty dir
    for d in 0..6 {
        let sub = src.join(format!("pasta-{d}")).join("subpasta");
        fs::create_dir_all(&sub).unwrap();
        for f in 0..10 {
            fs::write(
                sub.join(format!("arquivo-{f}.txt")),
                format!("Dados de teste {d}/{f} com acentuação."),
            )
            .unwrap();
        }
    }
    fs::create_dir_all(src.join("pasta.vazia")).unwrap();

    let prepared = Arc::new(AtomicBool::new(false));
    let dst_check = dst.clone();
    let prep_clone = Arc::clone(&prepared);
    let res = FileOperationService::copy(
        &[src.clone(), src.join("pasta-0/subpasta/arquivo-0.txt")], // overlapping selection normalized!
        &dst,
        8,
        8,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        Some(
            move |p: gt_files::core::operation_progress::OperationProgress| {
                if matches!(p.phase, OperationPhase::Scanning) {
                    assert!(
                        fs::read_dir(&dst_check).unwrap().next().is_none(),
                        "No destination writes during Scanning!"
                    );
                }
                if p.phase == OperationPhase::Preparing {
                    assert_eq!(p.total_files, 60);
                    prep_clone.store(true, Ordering::SeqCst);
                }
                if p.phase == OperationPhase::Copying {
                    assert!(prep_clone.load(Ordering::SeqCst));
                }
            },
        ),
    );

    assert!(!res.cancelled);
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    assert_eq!(res.final_progress.percent(), 100.0);
    assert_eq!(res.final_progress.completed_files, 60);
    assert_eq!(res.final_progress.in_flight_bytes, 0);

    let copied_root = dst.join("source");
    assert!(copied_root.join("pasta.vazia").is_dir());
    for d in 0..6 {
        for f in 0..10 {
            let rel = format!("pasta-{d}/subpasta/arquivo-{f}.txt");
            assert_eq!(
                sha256_file(&src.join(&rel)),
                sha256_file(&copied_root.join(&rel))
            );
        }
    }

    // Rename conflict creates `source (2)`
    let second = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src),
        &dst,
        4,
        4,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert!(second.errors.is_empty());
    assert!(dst.join("source (2)").is_dir());

    // Recursive copy blocked
    let rec = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src),
        &src.join("child"),
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert_eq!(rec.errors.len(), 1);
    assert!(!src.join("child").exists());

    // Root `/` blocked
    let root_err = FileOperationService::copy::<fn(_)>(
        &[PathBuf::from("/")],
        &dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert_eq!(root_err.errors.len(), 1);
    assert_eq!(root_err.processed, 0);

    // Replace conflict merges directories & replaces matching files while preserving extras
    let merge_src = tmp.path().join("merge-src/pacote");
    let merge_dst = tmp.path().join("merge-dst");
    fs::create_dir_all(merge_src.join("nested")).unwrap();
    fs::create_dir_all(merge_dst.join("pacote/nested")).unwrap();
    fs::write(merge_src.join("shared.txt"), "novo conteúdo").unwrap();
    fs::write(merge_src.join("nested/new.txt"), "arquivo novo").unwrap();
    fs::write(merge_dst.join("pacote/shared.txt"), "antigo").unwrap();
    fs::write(merge_dst.join("pacote/keep.txt"), "preservar").unwrap();

    let merged = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&merge_src),
        &merge_dst,
        4,
        4,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        None,
    );
    assert!(merged.errors.is_empty(), "{:?}", merged.errors);
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/shared.txt")).unwrap(),
        "novo conteúdo"
    );
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/keep.txt")).unwrap(),
        "preservar"
    );
    assert_eq!(
        fs::read_to_string(merge_dst.join("pacote/nested/new.txt")).unwrap(),
        "arquivo novo"
    );

    // Replace refuses to overwrite read-only destination file
    let ro_dst = tmp.path().join("ro-dst");
    fs::create_dir_all(&ro_dst).unwrap();
    let ro_file = ro_dst.join("shared.txt");
    fs::write(&ro_file, "protegido").unwrap();
    set_read_only(&ro_file, true);
    let ro_res = FileOperationService::copy::<fn(_)>(
        &[merge_src.join("shared.txt")],
        &ro_dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        None,
    );
    assert_eq!(ro_res.errors.len(), 1);
    assert_eq!(fs::read_to_string(&ro_file).unwrap(), "protegido");
    set_read_only(&ro_file, false);

    // TOCTOU: destination file modified mid-copy is rejected before publication & temp cleaned!
    let toctou_dst = tmp.path().join("toctou");
    fs::create_dir_all(&toctou_dst).unwrap();
    let toctou_target = toctou_dst.join("shared.txt");
    fs::write(&toctou_target, "snapshot inicial").unwrap();
    let src_file = merge_src.join("shared.txt");
    let planned = PlannedFile {
        source: src_file.clone(),
        target: Some(toctou_target.clone()),
        snapshot: FileSnapshot::from_metadata(&fs::symlink_metadata(&src_file).unwrap()),
        conflict_mode: CopyConflictMode::Replace,
        existing_target: capture_destination_file(&toctou_target).unwrap(),
    };
    let mut copier = NativeCopier::new();
    let mut mutated = false;
    let err = copy_planned_file(&planned, &mut copier, &CancelToken::new(), &mut |_| {
        if !mutated {
            mutated = true;
            fs::write(&toctou_target, "modificado concorrentemente!").unwrap();
        }
        Ok(())
    });
    assert!(err.is_err());
    assert_eq!(
        fs::read_to_string(&toctou_target).unwrap(),
        "modificado concorrentemente!"
    );
    // Verify no leftover .gt-*.tmp files
    for e in fs::read_dir(&toctou_dst).unwrap().flatten() {
        assert!(!e.file_name().to_string_lossy().ends_with(".tmp"));
    }

    // Symlink in destination component rejected
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("sentinel.txt"), "intacto").unwrap();
    let link_dst = tmp.path().join("link-dst");
    symlink(&outside, &link_dst).unwrap();
    let link_res = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src_file),
        &link_dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        None,
    );
    assert!(!link_res.errors.is_empty());
    assert!(!outside.join("shared.txt").exists());

    // Delete protects read-only and late-created files, removes scanned regular files & empty dirs bottom-up
    let del_dir = tmp.path().join("del-guard");
    fs::create_dir_all(&del_dir).unwrap();
    fs::write(del_dir.join("normal.txt"), "ok").unwrap();
    let ro_del = del_dir.join("readonly.txt");
    fs::write(&ro_del, "protegido").unwrap();
    set_read_only(&ro_del, true);

    let del_res = FileOperationService::delete::<fn(_)>(
        std::slice::from_ref(&del_dir),
        4,
        4,
        CancelToken::new(),
        1,
        None,
    );
    assert!(!del_dir.join("normal.txt").exists());
    assert!(ro_del.exists()); // Read-only preserved!
    assert!(del_dir.exists()); // Non-empty dir not force-deleted!
    assert!(del_res.errors.len() >= 2);
    assert!(del_res.final_progress.percent() < 100.0);
    set_read_only(&ro_del, false);

    // Clean full bottom-up delete of copied_root
    let full_del = FileOperationService::delete::<fn(_)>(
        std::slice::from_ref(&copied_root),
        8,
        8,
        CancelToken::new(),
        1,
        None,
    );
    assert!(full_del.errors.is_empty(), "{:?}", full_del.errors);
    assert!(!copied_root.exists());
    assert!(src.join("pasta-0/subpasta/arquivo-0.txt").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn cancelling_continuous_write_before_publication_preserves_both_paths() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("origem");
    let dest = tmp.path().join("destino");
    fs::create_dir(&dest).unwrap();
    let target = dest.join("arquivo");
    fs::write(&source, b"conteudo").unwrap();
    File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_len((32 << 20) + 17)
        .unwrap();
    let snapshot = FileSnapshot::from_metadata(&fs::metadata(&source).unwrap());
    let mut copier = NativeCopier::new();
    copier.continuous_write = true;
    for replace in [false, true] {
        if replace {
            fs::write(&target, b"anterior").unwrap();
        }
        let plan = PlannedFile {
            source: source.clone(),
            target: Some(target.clone()),
            snapshot,
            conflict_mode: CopyConflictMode::Replace,
            existing_target: capture_destination_file(&target).unwrap(),
        };
        let token = CancelToken::new();
        let mut written = 0;
        let err = copy_planned_file(&plan, &mut copier, &token, &mut |n| {
            written += n;
            if written == snapshot.len {
                token.cancel();
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        assert_eq!(written, snapshot.len);
        assert_eq!(fs::metadata(&source).unwrap().len(), snapshot.len);
        assert_eq!(fs::read_dir(&dest).unwrap().count(), usize::from(replace));
        if replace {
            assert_eq!(fs::read(&target).unwrap(), b"anterior");
        }
    }
}

/// Cópia sem arquivo a substituir: nada aparece na pasta antes de ficar pronto, um arquivo que
/// surgiu no meio é preservado e um link no caminho de destino não é atravessado.
#[test]
fn test_copy_new_file_appears_only_complete_and_never_overwrites() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem.bin");
    fs::write(&src, vec![7u8; 300_000]).unwrap();
    #[cfg(unix)]
    fs::set_permissions(&src, fs::Permissions::from_mode(0o640)).unwrap();
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&dst).unwrap();
    let plan = |target: PathBuf| PlannedFile {
        source: src.clone(),
        target: Some(target),
        snapshot: FileSnapshot::from_metadata(&fs::symlink_metadata(&src).unwrap()),
        conflict_mode: CopyConflictMode::Rename,
        existing_target: None,
    };
    let mut copier = NativeCopier::new();

    let target = dst.join("copia.bin");
    let mut seen_during_copy = usize::MAX;
    copy_planned_file(
        &plan(target.clone()),
        &mut copier,
        &CancelToken::new(),
        &mut |_| {
            // No Linux o arquivo nasce sem nome. No Windows o nome aparece, mas ninguém abre o arquivo
            // antes de ele ficar pronto.
            seen_during_copy = fs::read_dir(&dst)
                .unwrap()
                .filter(|e| File::open(e.as_ref().unwrap().path()).is_ok())
                .count();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen_during_copy, 0, "nada visível na pasta durante a cópia");
    assert_eq!(fs::read(&target).unwrap(), fs::read(&src).unwrap());
    let (m_src, m_dst) = (fs::metadata(&src).unwrap(), fs::metadata(&target).unwrap());
    #[cfg(unix)]
    assert_eq!(m_dst.permissions().mode() & 0o777, 0o640);
    assert_eq!(m_dst.modified().unwrap(), m_src.modified().unwrap());

    let late = dst.join("tardio.bin");
    // Um arquivo que surge no meio da cópia é preservado (Linux). No Windows o nome fica reservado
    // desde o início, então o intruso nem consegue surgir: ele é que aparece antes, aqui.
    if cfg!(windows) {
        fs::write(&late, "intruso").unwrap();
    }
    let err = copy_planned_file(
        &plan(late.clone()),
        &mut copier,
        &CancelToken::new(),
        &mut |_| {
            if cfg!(unix) {
                fs::write(&late, "intruso").unwrap();
            }
            Ok(())
        },
    );
    assert!(err.is_err());
    assert_eq!(fs::read_to_string(&late).unwrap(), "intruso");
    assert_eq!(
        fs::read_dir(&dst).unwrap().count(),
        2,
        "sem sobra de temporário"
    );

    let outside = tmp.path().join("fora");
    fs::create_dir_all(&outside).unwrap();
    let link = tmp.path().join("atalho");
    symlink(&outside, &link).unwrap();
    assert!(
        copy_planned_file(
            &plan(link.join("x.bin")),
            &mut copier,
            &CancelToken::new(),
            &mut |_| Ok(())
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

/// Entre a varredura e a exclusão: um arquivo trocado por outro de mesmo tamanho e mesma data
/// fica, e uma pasta trocada por link não leva a apagar nada do outro lado.
#[test]
fn test_delete_keeps_swapped_file_and_does_not_follow_swapped_folder() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("apagar");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "aaaa").unwrap();
    fs::write(root.join("b.txt"), "bbbb").unwrap();
    fs::write(root.join("sub/c.txt"), "cccc").unwrap();
    let outside = tmp.path().join("fora");
    fs::create_dir_all(&outside).unwrap();

    let (root2, outside2) = (root.clone(), outside.clone());
    let swapped = AtomicBool::new(false);
    let same_size_and_date = |from: &Path, to: &Path| {
        let mtime = fs::metadata(from).unwrap().modified().unwrap();
        fs::write(to, "xxxx").unwrap();
        File::options()
            .write(true)
            .open(to)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    };
    let res = FileOperationService::delete(
        std::slice::from_ref(&root),
        1,
        1,
        CancelToken::new(),
        1,
        Some(
            move |p: gt_files::core::operation_progress::OperationProgress| {
                if p.phase == OperationPhase::Deleting && !swapped.swap(true, Ordering::SeqCst) {
                    let a = root2.join("a.txt");
                    fs::rename(&a, root2.join("a.old")).unwrap();
                    same_size_and_date(&root2.join("a.old"), &a);
                    same_size_and_date(&root2.join("sub/c.txt"), &outside2.join("c.txt"));
                    fs::rename(root2.join("sub"), root2.join("sub.real")).unwrap();
                    symlink(&outside2, root2.join("sub")).unwrap();
                }
            },
        ),
    );
    assert!(!root.join("b.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "xxxx",
        "o arquivo novo ficou"
    );
    assert_eq!(
        fs::read_to_string(outside.join("c.txt")).unwrap(),
        "xxxx",
        "nada do outro lado do link"
    );
    assert!(root.join("sub.real/c.txt").exists());
    assert!(res.errors.len() >= 2, "{:?}", res.errors);
}

/// Entre a varredura e a substituição: um destino trocado por outro arquivo de mesmo tamanho e
/// mesma data é preservado.
#[test]
fn test_replace_keeps_swapped_destination_file() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem/pacote");
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(dst.join("pacote")).unwrap();
    fs::write(src.join("a.txt"), "novo").unwrap();
    let target = dst.join("pacote/a.txt");
    fs::write(&target, "aaaa").unwrap();

    let target2 = target.clone();
    let swapped = AtomicBool::new(false);
    let res = FileOperationService::copy(
        std::slice::from_ref(&src),
        &dst,
        1,
        1,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(
            move |p: gt_files::core::operation_progress::OperationProgress| {
                if p.phase == OperationPhase::Copying && !swapped.swap(true, Ordering::SeqCst) {
                    let mtime = fs::metadata(&target2).unwrap().modified().unwrap();
                    fs::rename(&target2, target2.with_extension("old")).unwrap();
                    fs::write(&target2, "xxxx").unwrap();
                    File::options()
                        .write(true)
                        .open(&target2)
                        .unwrap()
                        .set_modified(mtime)
                        .unwrap();
                }
            },
        ),
    );
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "xxxx",
        "o arquivo novo ficou"
    );
    assert_eq!(res.errors.len(), 1, "{:?}", res.errors);
}

/// Mover para outra pasta mesclando ("Substituir"): só sai da origem o que foi copiado; um
/// arquivo criado na origem durante a cópia fica lá.
#[test]
fn test_move_merge_keeps_file_created_during_copy() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("origem/pacote");
    let dst = tmp.path().join("destino");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(dst.join("pacote")).unwrap();
    for i in 0..20 {
        fs::write(src.join(format!("f{i}.txt")), format!("dado {i}")).unwrap();
    }
    let late = src.join("tardio.txt");
    let late2 = late.clone();
    let res = FileOperationService::move_items(
        std::slice::from_ref(&src),
        &dst,
        2,
        2,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(
            move |p: gt_files::core::operation_progress::OperationProgress| {
                if p.phase == OperationPhase::Copying && !late2.exists() {
                    fs::write(&late2, "novo").unwrap();
                }
            },
        ),
    );
    // A pasta de origem não sai (o arquivo novo está nela) e isso é avisado.
    assert_eq!(res.errors.len(), 1, "{:?}", res.errors);
    assert!(
        res.errors[0].contains(&*Path::new("origem").join("pacote").to_string_lossy()),
        "{:?}",
        res.errors
    );
    for i in 0..20 {
        assert_eq!(
            fs::read_to_string(dst.join(format!("pacote/f{i}.txt"))).unwrap(),
            format!("dado {i}")
        );
        assert!(!src.join(format!("f{i}.txt")).exists());
    }
    assert_eq!(fs::read_to_string(&late).unwrap(), "novo");
}

#[test]
fn test_folder_statistics_service_workers_and_circular_symlink() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("stats");
    fs::create_dir_all(&root).unwrap();
    for d in 0..10 {
        let sub = root.join(format!("d-{d}")).join("nested");
        fs::create_dir_all(&sub).unwrap();
        for f in 0..10 {
            fs::write(sub.join(format!("f-{f}.dat")), vec![0u8; f * 17]).unwrap();
        }
    }
    fs::write(root.join(".hidden.dat"), vec![1u8; 123]).unwrap();
    fs::create_dir_all(root.join("empty")).unwrap();
    // Circular symlink must be skipped and counted without looping!
    symlink(&root, root.join("loop")).unwrap();

    let expected_bytes: u64 = 10 * (0..10u64).map(|f| f * 17).sum::<u64>() + 123;
    for workers in [1, 8, 32] {
        let stats =
            FolderStatisticsService::scan::<fn(_)>(&root, workers, CancelToken::new(), 1, None);
        assert_eq!(stats.state, FolderScanState::Completed);
        assert_eq!(stats.files, 101);
        assert_eq!(stats.folders, 21); // 10 d-* + 10 nested + 1 empty
        assert_eq!(stats.bytes, expected_bytes);
        assert_eq!(stats.skipped_links, 1);
        assert!(stats.is_partial());
        assert_eq!(stats.errors, 0);
    }

    // Direct symlink root not traversed
    let link_stats =
        FolderStatisticsService::scan::<fn(_)>(&root.join("loop"), 4, CancelToken::new(), 1, None);
    assert_eq!(link_stats.skipped_links, 1);
    assert_eq!(link_stats.files, 0);
}

#[test]
fn test_seven_zip_real_compress_and_extract() {
    let Ok(exe) = SevenZipIntegration::find_executable() else {
        return; // Skip if 7z not installed in minimal CI container
    };
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("arquivos & acentuação");
    let src_dir = root.join("Pasta ação");
    fs::create_dir_all(src_dir.join("vazia")).unwrap();
    fs::write(
        src_dir.join("relatório.txt"),
        "Conteúdo íntegro com acentos!",
    )
    .unwrap();
    let special1 = root.join("@lista.txt");
    let special2 = root.join("-nomes.txt");
    fs::write(&special1, "arroba").unwrap();
    fs::write(&special2, "hifen").unwrap();
    fs::write(root.join("nao-selecionado.txt"), "fora").unwrap();

    let archive_path;
    let list_file;
    {
        let job = SevenZipIntegration::prepare_compression(
            &[
                src_dir.clone(),
                src_dir.join("relatório.txt"),
                special1.clone(),
                special2.clone(),
            ],
            Some(exe.clone()),
            &CompressionOptions {
                format: CompressionFormat::SevenZ,
                level: 1,
                ..Default::default()
            },
        )
        .unwrap();
        archive_path = job.destination.clone();
        list_file = job.list_file_path().unwrap();
        assert_eq!(fs::read_to_string(&list_file).unwrap().lines().count(), 3);
        let code = job.run::<fn(u8)>(&CancelToken::new(), None).unwrap();
        assert_eq!(code, 0);
    }
    assert!(archive_path.is_file());
    assert!(
        !list_file.exists(),
        "Temp selection list must be cleaned up!"
    );

    // Extract to named folder
    let extract_job =
        SevenZipIntegration::prepare_extraction(&archive_path, true, Some(exe), None).unwrap();
    assert_eq!(
        extract_job
            .run::<fn(u8)>(&CancelToken::new(), None)
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(extract_job.destination.join("Pasta ação/relatório.txt")).unwrap(),
        "Conteúdo íntegro com acentos!"
    );
    assert!(extract_job.destination.join("Pasta ação/vazia").is_dir());
    assert!(!extract_job.destination.join("nao-selecionado.txt").exists());

    assert_eq!(
        SevenZipIntegration::archive_folder_name(Path::new("backup.tar.gz")),
        "backup"
    );
    assert_eq!(
        SevenZipIntegration::archive_folder_name(Path::new("volume.7z.001")),
        "volume"
    );
    assert!(SevenZipIntegration::is_archive(Path::new("A.RAR")));
    assert!(!SevenZipIntegration::is_archive(Path::new("A.TXT")));
}

#[test]
fn test_settings_migration_metrics_and_linux_helpers() {
    // v0 -> v1 -> v2 migration
    let mut old: ExplorerSettings =
        serde_json::from_str(r#"{"Scanners":2,"Workers":4,"Favorites":["/home/user/Projetos"]}"#)
            .unwrap();
    old.normalize();
    assert_eq!(old.operation_profile_version, 2);
    assert_eq!(old.copy_scanners, 32);
    assert_eq!(old.copy_workers, 8);
    assert_eq!(old.delete_scanners, 32);
    assert_eq!(old.delete_workers, 8);
    assert_eq!(old.favorites, vec!["/home/user/Projetos"]);
    assert_eq!(old.theme_mode, ThemeMode::System);
    assert_eq!(old.file_row_height, DEFAULT_FILE_ROW_HEIGHT);

    // Compact row heights and theme mode persist across save & reload
    let tmp_theme = TempDir::new().unwrap();
    let cfg_theme = tmp_theme.path().join("theme.json");
    let mut custom_ui = ExplorerSettings {
        file_row_height: 22,
        theme_mode: ThemeMode::Dark,
        continuous_write: true,
        ..Default::default()
    };
    custom_ui.save_to(&cfg_theme).unwrap();
    let loaded_ui = ExplorerSettings::load_from(&cfg_theme);
    assert_eq!(loaded_ui.file_row_height, 22);
    assert_eq!(loaded_ui.theme_mode, ThemeMode::Dark);
    assert!(loaded_ui.continuous_write);

    // v1 -> v2 inherits custom shared profile into both Copy and Delete
    let mut v1: ExplorerSettings = serde_json::from_str(
        r#"{"OperationProfileVersion":1,"Scanners":16,"Workers":32,"RefreshIntervalSeconds":2,"FileRowHeight":60,"Favorites":["/tmp"]}"#,
    )
    .unwrap();
    v1.normalize();
    assert!(!v1.continuous_write);
    assert!(!ExplorerSettings::default().continuous_write);
    assert_eq!(
        v1.get_operation_profile(false),
        OperationProfile {
            scanners: 16,
            workers: 32,
            refresh_interval_seconds: 2
        }
    );
    assert_eq!(
        v1.get_operation_profile(true),
        OperationProfile {
            scanners: 16,
            workers: 32,
            refresh_interval_seconds: 2
        }
    );
    assert_eq!(v1.file_row_height, 60);

    // Atomic save + reload resets search_subfolders to true
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("settings.json");
    v1.search_subfolders = false;
    v1.copy_workers = 4;
    v1.delete_workers = 16;
    v1.save_to(&cfg).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    for obsolete in ["Scanners", "Workers", "SearchSubfolders"] {
        assert!(stored.get(obsolete).is_none(), "{obsolete}");
    }
    let reloaded = ExplorerSettings::load_from(&cfg);
    assert!(reloaded.search_subfolders);
    assert_eq!(reloaded.copy_workers, 4);
    assert_eq!(reloaded.delete_workers, 16);

    // OperationMetrics lock-free & reporter
    let metrics = Arc::new(OperationMetrics::new());
    metrics.found_file(4_000_000, "large.dat");
    metrics.set_phase(OperationPhase::Copying);
    metrics.written(1_000_000);
    let s1 = metrics.snapshot();
    assert!((s1.percent() - 25.0).abs() < 0.01);
    assert!(!s1.is_finishing_write());
    metrics.written(3_000_000);
    let finishing = metrics.snapshot();
    assert!(finishing.is_finishing_write());
    assert!(finishing.percent() < 100.0);
    metrics.complete_file(4_000_000, false);
    assert!(!metrics.snapshot().is_finishing_write());
    assert!((metrics.snapshot().percent() - 99.9).abs() < 0.01);
    metrics.set_phase(OperationPhase::Completed);
    assert_eq!(metrics.snapshot().percent(), 100.0);

    let reports = Arc::new(Mutex::new(Vec::new()));
    let rep_c = Arc::clone(&reports);
    let mut reporter = OperationReporter::start(
        Arc::clone(&metrics),
        Some(Arc::new(move |p| rep_c.lock().unwrap().push(p))),
        1,
    );
    reporter.stop();
    assert!(!reports.lock().unwrap().is_empty());

    // URI list roundtrip with spaces and accents
    let paths = vec![
        PathBuf::from("/tmp/Pasta ação/nota fiscal.xml"),
        PathBuf::from("/tmp/simples.txt"),
    ];
    let uri_list = paths_to_uri_list(&paths);
    assert_eq!(parse_uri_list(&uri_list), paths);
    assert_eq!(parse_uri_list(&format!("copy\n{uri_list}")), paths);
    assert!(expand_user_path("~").is_absolute());

    // Safe rename & conflict detection including broken symlinks
    let a = tmp.path().join("a.txt");
    let b = tmp.path().join("b.txt");
    fs::write(&a, "1").unwrap();
    safe_rename(&a, &b).unwrap();
    assert!(!a.exists() && b.is_file());
    let conflicts = detect_paste_conflicts(std::slice::from_ref(&b), tmp.path());
    assert_eq!(conflicts, vec!["b.txt".to_string()]);

    // Sort keeps directories pinned at top
    let mut items = vec![
        ExplorerItem {
            full_path: PathBuf::from("/z.txt"),
            name: "z.txt".into(),
            is_directory: false,
            is_symlink: false,
            created: Some(Timestamp::now()),
            modified: Some(Timestamp::now()),
            accessed: None,
            extension: "TXT".into(),
            size: 100,
            content_matches: None,
        },
        ExplorerItem {
            full_path: PathBuf::from("/a_dir"),
            name: "a_dir".into(),
            is_directory: true,
            is_symlink: false,
            created: Some(Timestamp::now()),
            modified: Some(Timestamp::now()),
            accessed: None,
            extension: String::new(),
            size: 0,
            content_matches: None,
        },
    ];
    sort_items(&mut items, SortColumn::Size, false);
    assert!(items[0].is_directory);
    assert!(!items[1].is_directory);
}

#[cfg(target_os = "linux")]
#[test]
fn test_storage_lsblk_usb_secondary_disks_luks_and_udisks_parsers() {
    // Realistic multi-disk Linux lsblk JSON:
    // - zram0 swap (skip)
    // - nvme1n1: system disk with GPT ESP (/boot) + Btrfs root with subvolumes (skip)
    // - nvme0n1: secondary internal NVMe with 1 mounted ext4 + 1 unmounted ext4 + 1 unmounted NTFS
    // - nvme2n1: hotplug USB/NVMe enclosure with unmounted Ventoy NTFS + VTOYEFI + VentoyDados NTFS
    // - sda: USB pendrive with locked LUKS partition
    let sample = r#"{
      "blockdevices": [
        {
          "name": "zram0", "path": "/dev/zram0", "fstype": "swap", "size": 17179869184,
          "mountpoint": "[SWAP]", "mountpoints": ["[SWAP]"], "rm": false, "hotplug": false, "type": "disk"
        },
        {
          "name": "nvme1n1", "path": "/dev/nvme1n1", "size": 1000204886016, "rm": false, "hotplug": false, "tran": "nvme", "type": "disk",
          "children": [
            {
              "name": "nvme1n1p1", "path": "/dev/nvme1n1p1", "pkname": "nvme1n1", "fstype": "vfat",
              "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "size": 2147483648,
              "mountpoint": "/boot", "mountpoints": ["/boot"], "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme1n1p2", "path": "/dev/nvme1n1p2", "pkname": "nvme1n1", "fstype": "btrfs",
              "size": 998055297024, "mountpoint": "/var/log",
              "mountpoints": ["/var/log", "/home", "/"], "rm": false, "hotplug": false, "type": "part"
            }
          ]
        },
        {
          "name": "nvme0n1", "path": "/dev/nvme0n1", "size": 1000204886016, "rm": false, "hotplug": false, "tran": "nvme", "type": "disk",
          "children": [
            {
              "name": "nvme0n1p1", "path": "/dev/nvme0n1p1", "pkname": "nvme0n1", "label": "win2025",
              "fstype": "ext4", "size": 500000000000, "mountpoint": "/run/media/user/win2025",
              "mountpoints": ["/run/media/user/win2025"], "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme0n1p2", "path": "/dev/nvme0n1p2", "pkname": "nvme0n1", "label": "vmlinux",
              "fstype": "ext4", "size": 107374182400, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": false, "type": "part"
            },
            {
              "name": "nvme0n1p3", "path": "/dev/nvme0n1p3", "pkname": "nvme0n1", "label": "bkKC3000",
              "fstype": "ntfs", "size": 394492739584, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": false, "type": "part"
            }
          ]
        },
        {
          "name": "nvme2n1", "path": "/dev/nvme2n1", "size": 1000204886016, "rm": false, "hotplug": true, "tran": "usb", "type": "disk",
          "children": [
            {
              "name": "nvme2n1p1", "path": "/dev/nvme2n1p1", "pkname": "nvme2n1", "label": "Ventoy",
              "fstype": "ntfs", "size": 194884124672, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": true, "type": "part"
            },
            {
              "name": "nvme2n1p2", "path": "/dev/nvme2n1p2", "pkname": "nvme2n1", "label": "VTOYEFI",
              "fstype": "vfat", "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "size": 33554432,
              "mountpoint": null, "mountpoints": [null], "rm": false, "hotplug": true, "type": "part"
            },
            {
              "name": "nvme2n1p3", "path": "/dev/nvme2n1p3", "pkname": "nvme2n1", "label": "VentoyDados",
              "fstype": "ntfs", "size": 805285224448, "mountpoint": null, "mountpoints": [null],
              "rm": false, "hotplug": true, "type": "part"
            }
          ]
        },
        {
          "name": "sda", "path": "/dev/sda", "size": 64000000000, "rm": true, "hotplug": true, "tran": "usb", "type": "disk",
          "children": [
            {
              "name": "sda1", "path": "/dev/sda1", "pkname": "sda", "label": "CofreUSB",
              "fstype": "crypto_LUKS", "size": 63999000000, "mountpoint": null, "mountpoints": [null],
              "rm": true, "hotplug": true, "type": "part"
            }
          ]
        }
      ]
    }"#;

    let vols = parse_lsblk_json(sample);
    let labels: Vec<&str> = vols.iter().map(|v| v.short_label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "win2025",
            "vmlinux",
            "bkKC3000",
            "Ventoy",
            "VentoyDados",
            "CofreUSB"
        ]
    );

    // Secondary internal disk partitions
    let win2025 = vols.iter().find(|v| v.short_label == "win2025").unwrap();
    assert!(win2025.is_mounted());
    assert!(!win2025.is_removable);
    assert_eq!(
        win2025.parent_disk.as_deref(),
        Some(Path::new("/dev/nvme0n1"))
    );

    let vmlinux = vols.iter().find(|v| v.short_label == "vmlinux").unwrap();
    assert!(!vmlinux.is_mounted());
    assert!(!vmlinux.is_removable);
    assert_eq!(vmlinux.display_name, "vmlinux · 100,00 GB");
    assert!(vmlinux.tooltip.contains("Não montado"));

    // Hotplug USB enclosure partitions inherit removable flag & parent disk
    let ventoy = vols.iter().find(|v| v.short_label == "Ventoy").unwrap();
    assert!(ventoy.is_removable);
    assert!(!ventoy.is_mounted());
    assert_eq!(
        ventoy.parent_disk.as_deref(),
        Some(Path::new("/dev/nvme2n1"))
    );

    // LUKS encrypted USB partition
    let luks = vols.iter().find(|v| v.short_label == "CofreUSB").unwrap();
    assert!(luks.is_encrypted);
    assert!(luks.is_removable);
    assert!(!luks.is_mounted());
    assert!(luks.display_name.contains("(LUKS)"));

    // UDisks2 output parsers (English, localized Portuguese, spaces in mountpoint)
    assert_eq!(
        parse_udisks_mount_output("Mounted /dev/nvme0n1p2 at /run/media/germano/vmlinux.\n"),
        Some(PathBuf::from("/run/media/germano/vmlinux"))
    );
    assert_eq!(
        parse_udisks_mount_output("Montado /dev/sdb1 em /run/media/germano/Meu Pendrive USB."),
        Some(PathBuf::from("/run/media/germano/Meu Pendrive USB"))
    );
    assert_eq!(
        parse_udisks_unlock_output("Unlocked /dev/sda1 as /dev/dm-0.\n"),
        Some(PathBuf::from("/dev/dm-0"))
    );
}

#[test]
fn storage_lists_system_root() {
    let live = list_storage_volumes();
    assert!(!live.is_empty());
    assert!(live[0].is_system_root);
    #[cfg(unix)]
    assert_eq!(live[0].mount_point.as_deref(), Some(Path::new("/")));
    assert_eq!(storage_state_signature(), storage_state_signature());
}

#[test]
fn test_network_uri_discovery_smb_parsers_and_bookmark_persistence() {
    use gt_files::core::network_models::{
        MountedNetworkShare, NetworkUnmountKind, mounted_share_matches_bookmark, split_host_port,
        validate_credential_value,
    };
    use gt_files::platform::network::disconnect_network_share;

    // IPv6 host bracket formatting, host:port splitting & display_label
    let ipv6_req = NetworkConnectRequest {
        protocol: NetworkProtocol::Smb,
        host: "fd00::10".to_string(),
        port: None,
        share_or_path: "Publico".to_string(),
        username: None,
        password: None,
        domain: None,
        prefer_kernel_cifs: false,
    };
    assert_eq!(ipv6_req.build_uri(false), "smb://[fd00::10]/Publico");
    assert_eq!(ipv6_req.display_label(), "fd00::10/Publico (SMB)");

    assert_eq!(
        split_host_port("192.168.1.10:4450", None),
        ("192.168.1.10".to_string(), Some(4450))
    );
    assert_eq!(
        split_host_port("[fd00::10]:2222", None),
        ("fd00::10".to_string(), Some(2222))
    );
    assert_eq!(
        split_host_port("fd00::10", None),
        ("fd00::10".to_string(), None)
    );

    // Custom port preserved in parse_network_uri and build_uri (not misidentified as IPv6)
    let sftp_port = parse_network_uri("sftp://admin@10.0.0.5:2222/srv/dados").unwrap();
    assert_eq!(sftp_port.protocol, NetworkProtocol::Sftp);
    assert_eq!(sftp_port.host, "10.0.0.5");
    assert_eq!(sftp_port.port, Some(2222));
    assert_eq!(sftp_port.share_or_path, "/srv/dados");
    assert_eq!(
        sftp_port.build_uri(false),
        "sftp://admin@10.0.0.5:2222/srv/dados"
    );

    let ipv6_port = parse_network_uri("sftp://admin@[fd00::10]:2222/srv").unwrap();
    assert_eq!(ipv6_port.host, "fd00::10");
    assert_eq!(ipv6_port.port, Some(2222));
    assert_eq!(
        ipv6_port.build_uri(false),
        "sftp://admin@[fd00::10]:2222/srv"
    );

    // Windows UNC paths
    let unc = parse_network_uri(r"\\192.168.1.10\Documentos\2026").unwrap();
    assert_eq!(unc.protocol, NetworkProtocol::Smb);
    assert_eq!(unc.host, "192.168.1.10");
    assert_eq!(unc.port, None);
    assert_eq!(unc.share_or_path, "Documentos/2026");

    let unc_host_only = parse_network_uri(r"\\SERVIDOR").unwrap();
    assert_eq!(unc_host_only.protocol, NetworkProtocol::Smb);
    assert_eq!(unc_host_only.host, "SERVIDOR");
    assert!(unc_host_only.share_or_path.is_empty());

    // SMB with domain;user:password and percent-encoded share
    let smb = parse_network_uri("smb://EMPRESA;joao:segredo@nas.local/Meus%20Documentos").unwrap();
    assert_eq!(smb.protocol, NetworkProtocol::Smb);
    assert_eq!(smb.domain.as_deref(), Some("EMPRESA"));
    assert_eq!(smb.username.as_deref(), Some("joao"));
    assert_eq!(smb.password.as_deref(), Some("segredo"));
    assert_eq!(smb.host, "nas.local");
    assert_eq!(smb.share_or_path, "Meus Documentos");
    assert_eq!(
        smb.build_uri(false),
        "smb://EMPRESA;joao@nas.local/Meus%20Documentos"
    );
    assert_eq!(
        smb.build_uri(true),
        "smb://EMPRESA;joao:segredo@nas.local/Meus%20Documentos"
    );

    // SFTP & NFS preserve absolute leading slash
    let sftp = parse_network_uri("sftp://admin@10.0.0.5/srv/dados").unwrap();
    assert_eq!(sftp.protocol, NetworkProtocol::Sftp);
    assert_eq!(sftp.username.as_deref(), Some("admin"));
    assert_eq!(sftp.host, "10.0.0.5");
    assert_eq!(sftp.share_or_path, "/srv/dados");
    assert_eq!(sftp.build_uri(false), "sftp://admin@10.0.0.5/srv/dados");

    let nfs = parse_network_uri("nfs://192.168.1.50/export/backup").unwrap();
    assert_eq!(nfs.protocol, NetworkProtocol::Nfs);
    assert_eq!(nfs.share_or_path, "/export/backup");

    let davs = parse_network_uri("davs://nuvem.local/remote.php/dav").unwrap();
    assert_eq!(davs.protocol, NetworkProtocol::WebDavs);
    assert_eq!(davs.host, "nuvem.local");

    assert!(parse_network_uri("/home/user/Documentos").is_none());
    assert!(parse_network_uri("https://example.com").is_none());

    // Credential newline injection rejected
    assert!(validate_credential_value("usuário", "admin").is_ok());
    assert!(validate_credential_value("senha", "abc\ndomain=evil").is_err());

    // Settings persistence: upsert (create + update), alphabetical sort, legacy JSON compat, and delete
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("net-settings.json");
    let mut settings = ExplorerSettings::default();
    let bm_z = NetworkBookmark {
        name: "Zeta NAS".to_string(),
        protocol: NetworkProtocol::Smb,
        host: "192.168.1.20".to_string(),
        port: None,
        share_or_path: "Documentos".to_string(),
        username: Some("germano".to_string()),
        domain: Some("WORKGROUP".to_string()),
        prefer_kernel_cifs: false,
    };
    let bm_a = NetworkBookmark {
        name: "Alpha SFTP".to_string(),
        protocol: NetworkProtocol::Sftp,
        host: "10.0.0.5".to_string(),
        port: Some(2222),
        share_or_path: "srv/dados".to_string(),
        username: Some("admin".to_string()),
        domain: None,
        prefer_kernel_cifs: false,
    };
    settings.upsert_network_bookmark(bm_z.clone());
    settings.upsert_network_bookmark(bm_a.clone());
    assert_eq!(settings.network_bookmarks.len(), 2);
    assert_eq!(settings.network_bookmarks[0].name, "Alpha SFTP");
    assert_eq!(settings.network_bookmarks[0].share_or_path, "/srv/dados");
    assert_eq!(settings.network_bookmarks[1].name, "Zeta NAS");

    // Upsert existing bookmark updates fields instead of duplicating
    let bm_z_updated = NetworkBookmark {
        name: "Zeta Financeiro".to_string(),
        protocol: NetworkProtocol::Smb,
        host: "192.168.1.20".to_string(),
        port: None,
        share_or_path: "/documentos/".to_string(),
        username: Some("Administrador".to_string()),
        domain: Some("EMPRESA".to_string()),
        prefer_kernel_cifs: true,
    };
    settings.upsert_network_bookmark(bm_z_updated.clone());
    assert_eq!(settings.network_bookmarks.len(), 2);
    assert_eq!(settings.network_bookmarks[1].name, "Zeta Financeiro");
    assert_eq!(
        settings.network_bookmarks[1].username.as_deref(),
        Some("Administrador")
    );
    assert!(settings.network_bookmarks[1].prefer_kernel_cifs);

    settings.save_to(&cfg).unwrap();
    let mut reloaded = ExplorerSettings::load_from(&cfg);
    assert_eq!(reloaded.network_bookmarks, settings.network_bookmarks);

    // Mounted share matching & KIO-FUSE session disconnect
    let mounted = MountedNetworkShare {
        display_name: "192.168.1.20/Documentos (SMB)".to_string(),
        mount_point: tmp.path().join("kio-sim"),
        source: "smb://Administrador@192.168.1.20/Documentos".to_string(),
        protocol_label: "SMB".to_string(),
        unmount_kind: NetworkUnmountKind::SessionManaged,
    };
    assert!(mounted_share_matches_bookmark(
        &mounted,
        &reloaded.network_bookmarks[1]
    ));
    assert!(disconnect_network_share(&mounted).is_ok());

    // Delete connection and persist deletion in settings.json
    assert!(reloaded.remove_network_bookmark(&bm_z_updated));
    assert_eq!(reloaded.network_bookmarks.len(), 1);
    assert_eq!(reloaded.network_bookmarks[0].name, "Alpha SFTP");
    reloaded.save_to(&cfg).unwrap();
    let after_del = ExplorerSettings::load_from(&cfg);
    assert_eq!(after_del.network_bookmarks.len(), 1);
    assert_eq!(after_del.network_bookmarks[0].name, "Alpha SFTP");

    // Legacy JSON without `Port` field loads cleanly
    let legacy_cfg = tmp.path().join("legacy-net.json");
    fs::write(
        &legacy_cfg,
        r#"{"NetworkBookmarks":[{"Name":"Legado","Protocol":"Smb","Host":"192.168.1.92","ShareOrPath":"Publico","Username":"user","Domain":null,"PreferKernelCifs":false}]}"#,
    )
    .unwrap();
    let legacy = ExplorerSettings::load_from(&legacy_cfg);
    assert_eq!(legacy.network_bookmarks.len(), 1);
    assert_eq!(legacy.network_bookmarks[0].port, None);
    assert_eq!(legacy.network_bookmarks[0].host, "192.168.1.92");
}

/// JSON inválido carrega o padrão, mas o original fica em `.bak` (favoritos, abas).
#[test]
fn invalid_settings_json_is_kept_as_bak() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("settings.json");
    fs::write(&cfg, r#"{"Favorites": ["#).unwrap();
    assert_eq!(ExplorerSettings::load_from(&cfg).scanners, 32);
    assert_eq!(
        fs::read_to_string(tmp.path().join("settings.json.bak")).unwrap(),
        r#"{"Favorites": ["#
    );
}

/// Pasta só do dono (0700) continua só do dono na cópia.
#[cfg(unix)]
#[test]
fn copied_private_folder_keeps_owner_only_mode() {
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("privada");
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.txt"), "x").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).unwrap();
    let dst = tmp.path().join("destino");
    fs::create_dir(&dst).unwrap();
    // No Linux a pasta nova herda o setgid da mãe (pasta de grupo), e ele fica.
    let setgid = if cfg!(target_os = "linux") { 0o2000 } else { 0 };
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755 | setgid)).unwrap();
    let res = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src),
        &dst,
        1,
        1,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert!(res.errors.is_empty(), "{:?}", res.errors);
    let mode = fs::metadata(dst.join("privada"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o700 | setgid);
}

#[test]
fn test_sort_places_ci_alphabetical_case_insensitive() {
    let mut favs = vec![
        Place {
            name: "zeta".to_string(),
            path: PathBuf::from("/tmp/zeta"),
        },
        Place {
            name: "Alpha".to_string(),
            path: PathBuf::from("/tmp/Alpha"),
        },
        Place {
            name: "projetos".to_string(),
            path: PathBuf::from("/b/projetos"),
        },
        Place {
            name: "Documentos".to_string(),
            path: PathBuf::from("/tmp/Documentos"),
        },
        Place {
            name: "arquivos".to_string(),
            path: PathBuf::from("/tmp/arquivos"),
        },
        Place {
            name: "beta".to_string(),
            path: PathBuf::from("/tmp/beta"),
        },
        Place {
            name: "Projetos".to_string(),
            path: PathBuf::from("/a/Projetos"),
        },
    ];

    sort_places_ci(&mut favs);

    let ordered: Vec<(&str, &str)> = favs
        .iter()
        .map(|p| (p.name.as_str(), p.path.to_str().unwrap()))
        .collect();
    assert_eq!(
        ordered,
        vec![
            ("Alpha", "/tmp/Alpha"),
            ("arquivos", "/tmp/arquivos"),
            ("beta", "/tmp/beta"),
            ("Documentos", "/tmp/Documentos"),
            ("Projetos", "/a/Projetos"),
            ("projetos", "/b/projetos"),
            ("zeta", "/tmp/zeta"),
        ]
    );
}

#[test]
fn test_binary_filter_three_layers_and_document_exceptions() {
    // KNOWN_BINARY_EXTENSIONS deve permanecer estritamente ordenado para binary_search
    assert!(
        KNOWN_BINARY_EXTENSIONS.windows(2).all(|w| w[0] < w[1]),
        "KNOWN_BINARY_EXTENSIONS fora de ordem alfabética"
    );

    assert!(is_known_binary_extension(Path::new("foto.PNG")));
    assert!(is_known_binary_extension(Path::new("libfoo.so")));
    assert!(is_known_binary_extension(Path::new("contrato.docx")));
    assert!(!is_known_binary_extension(Path::new("main.rs")));
    assert!(!is_known_binary_extension(Path::new("Makefile")));

    // Quando search_documents=true, DOCX/XLSX/PPTX/PDF NÃO são ignorados na Camada 1!
    assert!(is_skippable_binary_extension(
        Path::new("contrato.docx"),
        false
    ));
    assert!(!is_skippable_binary_extension(
        Path::new("contrato.docx"),
        true
    ));
    assert!(!is_skippable_binary_extension(
        Path::new("relatorio.pdf"),
        true
    ));
    assert!(is_skippable_binary_extension(Path::new("foto.png"), true));

    // Camada 2: magic bytes combinados, SEM bloquear BOM UTF-16/UTF-32
    assert!(has_binary_magic(b"\x7fELF\x02\x01"));
    assert!(has_binary_magic(b"%PDF-1.7\n"));
    assert!(has_binary_magic(b"\x89PNG\r\n\x1a\n"));
    assert!(has_binary_magic(b"PK\x03\x04test"));
    assert!(has_binary_magic(b"\x28\xb5\x2f\xfdzstd"));
    assert!(has_binary_magic(b"SQLite format 3\x00"));
    assert!(has_binary_magic(b"BZh9\x31\x41\x59\x26\x53\x59"));
    assert!(has_binary_magic(b"RIFF\x24\x00\x00\x00WEBP"));
    assert!(!has_binary_magic(b"\xff\xfeT\x00e\x00s\x00t\x00"));
    assert!(!has_binary_magic(b"\xfe\xff\x00T\x00e"));

    let (chars, ctrl) = count_disallowed_utf8_controls("Ação\r\n\tOK\x07\u{0085}");
    assert_eq!(chars, 11);
    assert_eq!(ctrl, 2); // \x07 e C1 U+0085
    // ESC de logs coloridos (ANSI) conta como texto, no caminho ASCII e no misto.
    assert_eq!(count_disallowed_utf8_controls("\x1b[31mERRO\x1b[0m").1, 0);
    assert_eq!(count_disallowed_utf8_controls("\x1b[31mAção\x1b[0m").1, 0);
}

#[test]
fn test_merged_find_text_unicode_highlights_whole_word_and_latin1_fallback() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();

    // Caso Unicode complexo herdado do FindTextInFilesRust2 ('İ' -> "i\u{307}" + 'Ação'/'AÇÃO' + emoji)
    let p_uni = tmp.path().join("unicode.txt");
    fs::write(&p_uni, "İstanbul İZMİR Ação 🚀 AÇÃO teste\n").unwrap();
    let mut w_uni = FindTextContentWorker::new("ação", false, ContentEncoding::Automatic).unwrap();
    let res_uni = w_uni.search_file(&p_uni, &cancel).unwrap();
    assert_eq!(res_uni.matching_lines, 1);
    let line = &res_uni.lines[0];
    assert_eq!(line.matches.len(), 2);
    assert_eq!(&line.text[line.matches[0].0..line.matches[0].1], "Ação");
    assert_eq!(&line.text[line.matches[1].0..line.matches[1].1], "AÇÃO");

    // Truncamento > 512 chars com multibyte mantém offsets válidos em UTF-8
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

    // Palavra inteira inclusive através da fronteira de bloco de 64 KiB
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

    // AutoUtf8OrLatin1: aceita ISO-8859-1 inclusive quando acento aparece após os 8 KiB iniciais,
    // mas continua rejeitando arquivo binário com byte NUL.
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

#[test]
fn test_search_service_binary_skip_previews_for_regex_boolean_and_export() {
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

    // Booleano também gera prévia destacada para os termos positivos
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

    // Virgula e *.* no FileSearchMatcher
    assert!(FileSearchMatcher::is_match("mod.m", Some("*.m, *.rs")));
    assert!(FileSearchMatcher::is_match("Makefile", Some("*.*")));

    // Exportação completa e apenas lista
    let explorer_items: Vec<ExplorerItem> = re_res
        .files
        .iter()
        .filter(|f| f.name == "nota.txt")
        .map(|f| ExplorerItem {
            full_path: f.full_path.clone(),
            name: f.name.clone(),
            is_directory: false,
            is_symlink: false,
            created: f.created,
            modified: f.modified,
            accessed: None,
            extension: "TXT".into(),
            size: f.length,
            content_matches: f.content_matches.clone(),
        })
        .collect();
    let out_full = tmp.path().join("export_full.txt");
    let out_list = tmp.path().join("export_list.txt");
    export_search_results(&out_full, &explorer_items, true).unwrap();
    export_search_results(&out_list, &explorer_items, false).unwrap();

    let full_txt = fs::read_to_string(&out_full).unwrap();
    assert!(full_txt.contains("nota.txt"));
    assert!(full_txt.contains("\tLinha 1: "));
    let list_txt = fs::read_to_string(&out_list).unwrap();
    assert!(!list_txt.contains("\tLinha 1:"));
    assert!(list_txt.contains("nota.txt"));
}

#[test]
fn test_boolean_and_regex_search_large_file_in_line_blocks() {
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
fn test_content_search_over_text_limit_searches_instead_of_failing() {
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
fn test_multiline_regex_limit_counts_characters_not_utf8_bytes() {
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
fn test_iso88591_and_ibm850_encodings_in_reader_and_search() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();

    // ISO-8859-1 (Latin-1): ó=0xF3, ç=0xE7, ã=0xE3, é=0xE9
    let p_iso = tmp.path().join("latin1.txt");
    let iso_bytes = b"Relat\xf3rio de a\xe7\xe3o e caf\xe9\n";
    fs::write(&p_iso, iso_bytes).unwrap();
    let iso_text =
        TextContentReader::read(&p_iso, false, ContentEncoding::Iso88591, &cancel).unwrap();
    assert_eq!(iso_text, "Relatório de ação e café\n");

    let mut w_iso = FindTextContentWorker::new("ação", false, ContentEncoding::Iso88591).unwrap();
    let r_iso = w_iso.search_file(&p_iso, &cancel).unwrap();
    assert_eq!(r_iso.matching_lines, 1);
    let m_iso = &r_iso.lines[0];
    assert_eq!(&m_iso.text[m_iso.matches[0].0..m_iso.matches[0].1], "ação");

    // IBM850 (CP850 / OEM DOS): ó=0xA2, ç=0x87, ã=0xC6, é=0x82, Ç=0x80, Ã=0xC7 + box-drawing ─(0xC4)
    let p_ibm = tmp.path().join("dos_oem.txt");
    let ibm_bytes = b"Relat\xa2rio de a\x87\xc6o e caf\x82 - \x80\xc7O \xc4\n";
    fs::write(&p_ibm, ibm_bytes).unwrap();
    let ibm_text =
        TextContentReader::read(&p_ibm, false, ContentEncoding::Ibm850, &cancel).unwrap();
    assert_eq!(ibm_text, "Relatório de ação e café - ÇÃO ─\n");

    let mut w_ibm = FindTextContentWorker::new("café", false, ContentEncoding::Ibm850).unwrap();
    let r_ibm = w_ibm.search_file(&p_ibm, &cancel).unwrap();
    assert_eq!(r_ibm.matching_lines, 1);
    assert_eq!(
        &r_ibm.lines[0].text[r_ibm.lines[0].matches[0].0..r_ibm.lines[0].matches[0].1],
        "café"
    );

    // Declaração XML `encoding="ibm850"` detectada automaticamente em `ContentEncoding::Automatic`
    let p_xml = tmp.path().join("dos.xml");
    fs::write(
        &p_xml,
        b"<?xml version=\"1.0\" encoding=\"ibm850\"?><nota>a\x87\xc6o</nota>",
    )
    .unwrap();
    let xml_text =
        TextContentReader::read(&p_xml, false, ContentEncoding::Automatic, &cancel).unwrap();
    assert_eq!(
        xml_text,
        "<?xml version=\"1.0\" encoding=\"ibm850\"?><nota>ação</nota>"
    );

    // FileSearchService completo em IBM850
    let svc_res = FileSearchService::search::<fn(_)>(
        tmp.path(),
        &SearchRequest {
            name_query: "dos_oem.txt".into(),
            contents_query: "relatório".into(),
            content_encoding: ContentEncoding::Ibm850,
            ..Default::default()
        },
        cancel,
        None,
    )
    .unwrap();
    assert_eq!(svc_res.files.len(), 1);
    assert_eq!(svc_res.files[0].name, "dos_oem.txt");
}

#[test]
fn test_export_directory_tree_recursive_sorted_and_symlink_safe() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("arvore");
    let alpha_sub = root.join("alpha").join("sub");
    let beta = root.join("Beta");
    let vazia = root.join("Vazia");
    fs::create_dir_all(&alpha_sub).unwrap();
    fs::create_dir_all(&beta).unwrap();
    fs::create_dir_all(&vazia).unwrap();

    fs::write(root.join("A.txt"), "a").unwrap();
    fs::write(root.join("z.txt"), "z").unwrap();
    fs::write(root.join(".oculto"), "h").unwrap();
    fs::write(beta.join("b.txt"), "b").unwrap();
    fs::write(alpha_sub.join("doc.md"), "doc").unwrap();

    symlink(&root, root.join("loop-root")).unwrap();
    symlink(root.join("A.txt"), root.join("link-a")).unwrap();

    // Salva dentro da própria pasta listada para confirmar que o arquivo de saída não entra na lista.
    let out_inside = root.join("Lista_Export.txt");
    let stats = export_directory_tree(&root, &out_inside, true).unwrap();
    assert_eq!(stats.folders, 4); // alpha, alpha/sub, Beta, Vazia
    assert_eq!(stats.files, 5); // .oculto, A.txt, z.txt, doc.md, b.txt
    assert_eq!(stats.symlinks, 2); // link-a, loop-root
    assert_eq!(stats.errors, 0);

    let text = fs::read_to_string(&out_inside).unwrap();
    assert!(text.contains(&format!("Pasta: {}", root.display())));
    assert!(text.contains("Total: 4 pasta(s) · 5 arquivo(s) · 2 link(s) simbólico(s)"));
    assert!(!text.contains("Lista_Export.txt"));

    let pos_a = text.find("A.txt").unwrap();
    let pos_z = text.find("z.txt").unwrap();
    assert!(pos_a < pos_z);

    let pos_alpha = text
        .find(&format!("[PASTA]   {}", root.join("alpha").display()))
        .unwrap();
    let pos_sub = text
        .find(&format!("[PASTA]   {}", alpha_sub.display()))
        .unwrap();
    let pos_doc = text
        .find(&format!("[ARQUIVO] {}", alpha_sub.join("doc.md").display()))
        .unwrap();
    let pos_beta = text.find(&format!("[PASTA]   {}", beta.display())).unwrap();
    let pos_vazia = text
        .find(&format!("[PASTA]   {}", vazia.display()))
        .unwrap();
    assert!(pos_alpha < pos_sub && pos_sub < pos_doc && pos_doc < pos_beta && pos_beta < pos_vazia);
    assert!(text.contains(&format!("[LINK]    {}", root.join("loop-root").display())));
    assert!(text.contains(&format!("[LINK]    {}", root.join("link-a").display())));

    // Sem arquivos ocultos
    let out_no_hidden = tmp.path().join("Lista_Sem_Ocultos.txt");
    let stats_no_hidden = export_directory_tree(&root, &out_no_hidden, false).unwrap();
    assert_eq!(stats_no_hidden.folders, 4);
    assert_eq!(stats_no_hidden.files, 5); // Lista_Export.txt passou a existir na pasta
    let text_no_hidden = fs::read_to_string(&out_no_hidden).unwrap();
    assert!(!text_no_hidden.contains(".oculto"));
    assert!(text_no_hidden.contains("Lista_Export.txt"));

    // Erro limpo se alvo for arquivo
    let err = export_directory_tree(&root.join("A.txt"), &out_no_hidden, true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn test_search_elapsed_time_and_ui_agnostic_result_rows() {
    use gt_files::core::models::{ContentMatchLine, ContentSearchSummary, format_elapsed_precise};
    use gt_files::core::search_results::{
        MAX_DISPLAY_BYTES, ResultRow, ResultRows, visit_ftf_line_segments,
    };
    use std::time::Duration;

    assert_eq!(format_elapsed_precise(Duration::ZERO), "00:00:00.000");
    assert_eq!(
        format_elapsed_precise(Duration::from_millis(142)),
        "00:00:00.142"
    );
    assert_eq!(
        format_elapsed_precise(Duration::from_secs(3723) + Duration::from_millis(456)),
        "01:02:03.456"
    );

    let tmp = TempDir::new().unwrap();
    let p1 = tmp.path().join("alpha.txt");
    let p2 = tmp.path().join("beta.txt");
    fs::write(&p1, "linha 1 <xml>\nAção & AÇÃO\n").unwrap();
    fs::write(&p2, "outra linha\n").unwrap();

    let progress_seen = Arc::new(AtomicBool::new(false));
    let ps = Arc::clone(&progress_seen);
    let res = FileSearchService::search(
        tmp.path(),
        &SearchRequest {
            contents_query: "ação".into(),
            contents_mode: ContentSearchMode::Literal,
            ..Default::default()
        },
        CancelToken::new(),
        Some(
            move |p: gt_files::app::search_service::FileSearchProgress| {
                let _ = p.elapsed;
                ps.store(true, Ordering::Relaxed);
            },
        ),
    )
    .unwrap();
    assert!(progress_seen.load(Ordering::Relaxed));
    assert_eq!(res.files.len(), 1);
    assert!(res.elapsed >= Duration::ZERO);

    let text = "Ação & <AÇÃO> 🚀";
    let start_a = text.find("Ação").unwrap();
    let start_b = text.find("AÇÃO").unwrap();
    let mut segs: Vec<(String, bool)> = Vec::new();
    visit_ftf_line_segments(
        42,
        text,
        &[
            (start_a, start_a + "Ação".len()),
            (start_b, start_b + "AÇÃO".len()),
        ],
        |s, hl| segs.push((s.to_owned(), hl)),
    );
    assert_eq!(segs[0].0, "    Linha 42: ");
    assert!(segs.iter().any(|(s, hl)| *hl && s == "AÇÃO"));
    assert!(segs.iter().any(|(s, hl)| *hl && s == "Ação"));

    let prefix = "áéíóú".repeat(600);
    let suffix = "çãõ".repeat(600);
    let long_text = format!("{prefix}ALVO{suffix}");
    assert!(long_text.len() > MAX_DISPLAY_BYTES);
    let m_pos = long_text.find("ALVO").unwrap();
    let mut long_segs: Vec<(String, bool)> = Vec::new();
    visit_ftf_line_segments(7, &long_text, &[(m_pos, m_pos + 4)], |s, hl| {
        long_segs.push((s.to_owned(), hl))
    });
    assert!(long_segs.iter().any(|(s, hl)| *hl && s == "ALVO"));
    let joined: String = long_segs.iter().map(|(s, _)| s.as_str()).collect();
    assert!(joined.contains("Linha 7: …"));
    assert!(joined.ends_with('…'));

    let mut it1 = ExplorerItem::from_path(&p1).unwrap();
    it1.content_matches = Some(ContentSearchSummary {
        matching_lines: 2,
        lines: vec![
            ContentMatchLine {
                line_number: 1,
                text: "u1".into(),
                matches: vec![],
            },
            ContentMatchLine {
                line_number: 2,
                text: "u2".into(),
                matches: vec![],
            },
        ],
        preview_truncated: false,
    });
    let it2 = ExplorerItem::from_path(&p2).unwrap();
    let items = [it1, it2];
    let rows = ResultRows::build(&items, &[0, 1]);
    let view: Vec<_> = rows.window(&items, 0..rows.len()).collect();
    assert!(matches!(view[0], ResultRow::Header(it) if it.full_path == p1));
    assert!(matches!(view[1], ResultRow::Line(l) if l.line_number == 1));
    assert!(matches!(view[2], ResultRow::Line(l) if l.line_number == 2));
    assert!(matches!(view[3], ResultRow::Blank));
    assert!(matches!(view[4], ResultRow::Header(it) if it.full_path == p2));
}

#[test]
fn empty_paths_never_select_the_working_directory() {
    // Um processo separado mantém a pasta de trabalho dos demais testes intacta.
    const CHILD: &str = "GT_TEST_EMPTY_PATHS_DIR";
    let Some(dir) = std::env::var_os(CHILD) else {
        let temp = TempDir::new().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "empty_paths_never_select_the_working_directory"])
            .env(CHILD, temp.path())
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(fs::read(temp.path().join("item")).unwrap(), b"ok");
        return;
    };
    assert_eq!(
        fs::canonicalize(dir).unwrap(),
        fs::canonicalize(".").unwrap()
    );
    assert!(fs::read_dir(".").unwrap().next().is_none());
    let file = PathBuf::from("item");
    let dest = Path::new("dest");
    fs::write(&file, b"ok").unwrap();
    fs::create_dir(dest).unwrap();
    let paths = [file.clone(), PathBuf::new()];
    let mode = CopyConflictMode::Rename;
    let token = CancelToken::new;
    for result in [
        FileOperationService::copy::<fn(_)>(&paths, dest, 1, 1, token(), 1, mode, None),
        FileOperationService::copy::<fn(_)>(
            &paths[..1],
            Path::new(""),
            1,
            1,
            token(),
            1,
            mode,
            None,
        ),
        FileOperationService::move_items::<fn(_)>(&paths, dest, 1, 1, token(), 1, mode, None),
        FileOperationService::delete::<fn(_)>(&paths, 1, 1, token(), 1, None),
    ] {
        assert_eq!(result.processed, 0);
        assert_eq!(result.final_progress.errors, 1);
        assert_eq!(result.errors.len(), 1);
    }
    assert!(SevenZipIntegration::suggest_archive_path(&paths, CompressionFormat::Zip).is_err());
    assert_eq!(fs::read_dir(dest).unwrap().count(), 0);
}

/// Os argumentos de `cp`/`rm` são do Linux; no Windows a elevação reexecuta o próprio programa.
#[cfg(target_os = "linux")]
#[test]
fn test_root_copy_and_delete_arg_builders_and_safety_guards() {
    use gt_files::app::file_operations::{build_root_copy_args, build_root_delete_args};
    use gt_files::platform::elevation::build_root_move_args;

    let tmp = TempDir::new().unwrap();
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let tricky = tmp.path().join("-rf");

    let copy_replace = build_root_copy_args(
        std::slice::from_ref(&tricky),
        &dest,
        CopyConflictMode::Replace,
    )
    .unwrap();
    assert_eq!(copy_replace[0], "cp");
    assert_eq!(copy_replace[1], "-a");
    assert_eq!(copy_replace[2], "-f");
    assert_eq!(copy_replace[3], "--target-directory");
    assert_eq!(copy_replace[5], "--");
    assert_eq!(copy_replace[6], tricky.as_os_str());

    let copy_rename = build_root_copy_args(
        std::slice::from_ref(&tricky),
        &dest,
        CopyConflictMode::Rename,
    )
    .unwrap();
    assert_eq!(copy_rename[2], "--backup=numbered");

    assert!(build_root_copy_args(&[], &dest, CopyConflictMode::Replace).is_err());
    assert!(build_root_copy_args(&[PathBuf::new()], &dest, CopyConflictMode::Rename).is_err());
    assert!(
        build_root_copy_args(
            std::slice::from_ref(&tricky),
            Path::new(""),
            CopyConflictMode::Rename
        )
        .is_err()
    );
    assert!(
        build_root_copy_args(
            std::slice::from_ref(&dest),
            &dest,
            CopyConflictMode::Replace
        )
        .is_err()
    );

    let moving = |paths: &[PathBuf]| build_root_move_args(paths, &dest, CopyConflictMode::Rename);
    let args = moving(std::slice::from_ref(&tricky)).unwrap();
    assert_eq!(args[0], "mv");
    assert_eq!(args[1], "--backup=numbered");
    assert_eq!(args[2], "--target-directory");
    assert_eq!(args[3], dest);
    assert_eq!(args[4], "--");
    assert_eq!(args[5], tricky);
    assert!(moving(&[]).is_err());
    assert!(moving(&[PathBuf::new()]).is_err());
    assert!(moving(&["/".into()]).is_err());
    assert!(moving(&[tmp.path().into()]).is_err());
    assert!(moving(&[dest.join("existing")]).is_err());
    assert!(moving(&[dest.join("../dest")]).is_err());

    let del_args = build_root_delete_args(std::slice::from_ref(&tricky)).unwrap();
    assert_eq!(del_args[0], "rm");
    assert_eq!(del_args[1], "-rf");
    assert_eq!(del_args[2], "--");
    assert_eq!(del_args[3], tricky.as_os_str());

    // Safety guard: never allow deleting `/`
    assert!(build_root_delete_args(&[PathBuf::from("/")]).is_err());
    assert!(build_root_delete_args(&[]).is_err());
    assert!(build_root_delete_args(&[tricky, PathBuf::new()]).is_err());
}

/// "Manter ambos" como root segue o motor normal: o item existente fica e o novo vira "nome (2)".
#[cfg(target_os = "linux")]
#[test]
fn root_keep_both_keeps_the_existing_item_and_renames_the_incoming_one() {
    use gt_files::app::file_operations::build_root_copy_args;
    use gt_files::platform::elevation::build_root_move_args;

    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("src");
    let dest = tmp.path().join("dest");
    fs::create_dir_all(src.join("pasta")).unwrap();
    fs::create_dir_all(dest.join("pasta")).unwrap();
    fs::write(src.join("pasta").join("novo.txt"), "novo").unwrap();
    fs::write(src.join("nota.txt"), "novo").unwrap();
    fs::write(dest.join("nota.txt"), "antigo").unwrap();
    // Executa o comando montado sem o pkexec, como o usuário atual.
    let run = |args: Vec<std::ffi::OsString>| {
        let status = std::process::Command::new(&args[0])
            .args(&args[1..])
            .status()
            .unwrap();
        assert!(status.success());
    };
    let sources = [src.join("nota.txt"), src.join("pasta")];

    let args = build_root_copy_args(&sources, &dest, CopyConflictMode::Rename).unwrap();
    assert_eq!(args[0], "sh");
    run(args);
    assert_eq!(fs::read_to_string(dest.join("nota.txt")).unwrap(), "antigo");
    assert_eq!(
        fs::read_to_string(dest.join("nota (2).txt")).unwrap(),
        "novo"
    );
    assert!(!dest.join("pasta").join("novo.txt").exists());
    assert!(dest.join("pasta (2)").join("novo.txt").exists());

    run(build_root_move_args(&sources, &dest, CopyConflictMode::Rename).unwrap());
    assert!(!src.join("nota.txt").exists() && !src.join("pasta").exists());
    assert_eq!(
        fs::read_to_string(dest.join("nota (3).txt")).unwrap(),
        "novo"
    );
    assert!(dest.join("pasta (3)").join("novo.txt").exists());
    // Nenhuma cópia de segurança "nome.~1~" do GNU.
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 6);
}

#[test]
fn window_geometry_persists_in_settings() {
    let tmp = TempDir::new().unwrap();
    let cfg = tmp.path().join("window-geom.json");
    let mut s = ExplorerSettings::default();
    assert_eq!(s.window_width, 1480);
    assert_eq!(s.window_height, 880);
    assert!(!s.window_maximized);
    s.window_width = 1600;
    s.window_height = 940;
    s.window_maximized = true;
    s.window_x = Some(120);
    s.window_y = Some(80);
    s.save_to(&cfg).unwrap();
    let loaded = ExplorerSettings::load_from(&cfg);
    assert_eq!(loaded.window_width, 1600);
    assert_eq!(loaded.window_height, 940);
    assert!(loaded.window_maximized);
    assert_eq!(loaded.window_x, Some(120));
    assert_eq!(loaded.window_y, Some(80));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_preserves_application_bundles_and_volume_roots() {
    use gt_files::app::file_operations::is_filesystem_root;
    for path in ["/", "/Volumes", "/Volumes/Backup", "/volumes/Externo/./"] {
        assert!(is_filesystem_root(Path::new(path)));
    }
    let tmp = TempDir::new().unwrap();
    let src = tmp.path().join("testes");
    let dst = tmp.path().join("saida");
    let app = src.join("Editor.app");
    let contents = app.join("Contents");
    fs::create_dir_all(&contents).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(contents.join("Info.plist"), "aplicativo").unwrap();
    fs::write(contents.join("dados"), "preservar").unwrap();
    symlink("dados", contents.join("atalho")).unwrap();
    let copy = FileOperationService::copy::<fn(_)>(
        std::slice::from_ref(&src),
        &dst,
        1,
        1,
        CancelToken::new(),
        1,
        CopyConflictMode::Rename,
        None,
    );
    assert!(!copy.errors.is_empty());
    assert!(!dst.join("testes/Editor.app").exists());
    let delete = FileOperationService::delete::<fn(_)>(
        std::slice::from_ref(&app),
        1,
        1,
        CancelToken::new(),
        1,
        None,
    );
    assert!(!delete.errors.is_empty());
    assert_eq!(
        fs::read_to_string(contents.join("atalho")).unwrap(),
        "preservar"
    );
    assert!(contents.join("Info.plist").is_file());
}

#[test]
fn cancellation_after_inventory_never_starts_copy_or_delete() {
    use gt_files::core::operation_progress::OperationProgress;
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("data");
    let dest = tmp.path().join("dst");
    fs::create_dir_all(folder.join("a/b")).unwrap();
    fs::write(folder.join("a/b/input"), b"preserve").unwrap();

    for deleting in [false, true] {
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let progress = Some(move |p: OperationProgress| {
            if p.phase == OperationPhase::Preparing {
                assert_eq!((p.total_files, p.total_directories), (1, 3));
                stop.cancel();
            }
        });
        let paths = std::slice::from_ref(&folder);
        let result = if deleting {
            FileOperationService::delete(paths, 8, 8, cancel, 1, progress)
        } else {
            FileOperationService::copy(
                paths,
                &dest,
                8,
                8,
                cancel,
                1,
                CopyConflictMode::Rename,
                progress,
            )
        };
        assert!(result.cancelled);
        assert_eq!(result.final_progress.phase, OperationPhase::Cancelled);
        assert_eq!(result.processed, 0);
        assert!(!dest.exists());
        assert_eq!(fs::read(folder.join("a/b/input")).unwrap(), b"preserve");
    }
}

#[test]
fn replace_cannot_overwrite_another_selected_source() {
    let tmp = TempDir::new().unwrap();
    let incoming = tmp.path().join("in/a");
    let dest = tmp.path().join("out");
    fs::create_dir_all(incoming.join("b")).unwrap();
    fs::create_dir_all(dest.join("a/b")).unwrap();
    fs::write(incoming.join("b/file"), b"new").unwrap();
    let selected = dest.join("a/b/file");
    fs::write(&selected, b"original").unwrap();
    let result = FileOperationService::copy::<fn(_)>(
        &[incoming, selected.clone()],
        &dest,
        4,
        4,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        None,
    );
    assert_eq!(result.final_progress.errors, 1);
    assert_eq!(fs::read(selected).unwrap(), b"original");
    assert_eq!(fs::read(dest.join("file")).unwrap(), b"original");
}

#[test]
fn office_strict_shared_strings_empty_cells_and_malformed_input() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("data.xlsx");
    let shared = r#"<sst xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main">
        <si/><si><r><t>A&amp;B</t></r><rPh><t>skip</t></rPh><r><t><![CDATA[<C>]]></t></r></si>
        </sst>"#;
    let sheet = r#"<worksheet xmlns="http://purl.oclc.org/ooxml/spreadsheetml/main">
        <sheetData><row><c/><c t="s"><v>1</v></c><c t="inlineStr"><is><t>caf&#233;</t></is></c>
        <c t="b"><v>0</v></c><c t="b"><v>1</v></c></row><row/></sheetData></worksheet>"#;
    let read = |cancel: &CancelToken| {
        TextContentReader::read(&path, true, ContentEncoding::Automatic, cancel)
    };
    let create = |xml: &str| {
        create_zip_package(
            &path,
            &[
                ("xl/sharedStrings.xml", shared),
                ("xl/worksheets/sheet1.xml", xml),
            ],
        );
    };
    let cancel = CancelToken::new();
    create(sheet);
    assert_eq!(
        read(&cancel).unwrap(),
        "\tA&B<C>\tcafé\tFALSE\tTRUE\t\n\n\n"
    );
    create(&sheet.replace("t=\"s\"><v>1", "t=\"s\"><v>3"));
    assert!(matches!(
        read(&cancel),
        Err(ContentReadError::InvalidData(_))
    ));
    create(&sheet.replace("</worksheet>", ""));
    assert!(matches!(
        read(&cancel),
        Err(ContentReadError::InvalidData(_))
    ));
    cancel.cancel();
    assert!(matches!(read(&cancel), Err(ContentReadError::Cancelled)));
}

#[test]
fn invalid_destination_after_inventory_stops_before_copy() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("origem");
    let dest = tmp.path().join("destino");
    fs::write(&source, "dados").unwrap();
    fs::create_dir(&dest).unwrap();

    let replaced = dest.clone();
    let changed = AtomicBool::new(false);
    let result = FileOperationService::copy(
        std::slice::from_ref(&source),
        &dest,
        4,
        4,
        CancelToken::new(),
        1,
        CopyConflictMode::Replace,
        Some(
            move |progress: gt_files::core::operation_progress::OperationProgress| {
                if progress.phase == OperationPhase::Preparing
                    && !changed.swap(true, Ordering::SeqCst)
                {
                    fs::remove_dir(&replaced).unwrap();
                    fs::write(&replaced, "preservar").unwrap();
                }
                assert_ne!(progress.phase, OperationPhase::Copying);
            },
        ),
    );
    assert_eq!(result.final_progress.errors, 1);
    assert_eq!(result.processed, 0);
    assert_eq!(fs::read_to_string(source).unwrap(), "dados");
    assert_eq!(fs::read_to_string(dest).unwrap(), "preservar");
}

#[cfg(target_os = "linux")]
#[test]
fn linux_network_discovery_parsers() {
    use gt_files::platform::linux::network_parsers::{parse_avahi_output, parse_smbclient_shares};
    // Avahi mDNS parser: merges protocols per host, prefers IPv4 over IPv6, skips loopback & fe80
    let avahi_raw = "\
+;eth0;IPv4;NAS;_smb._tcp;local
=;eth0;IPv6;Servidor\\032Escritorio;_smb._tcp;local;nas.local;fe80::1;445;
=;eth0;IPv4;Servidor\\032Escritorio;_smb._tcp;local;nas.local;192.168.1.20;445;
=;eth0;IPv4;Servidor\\032Escritorio;_sftp-ssh._tcp;local;nas.local;192.168.1.20;22;
=;lo;IPv4;Local;_smb._tcp;local;localhost;127.0.0.1;445;
=;eth0;IPv4;Impressora;_ipp._tcp;local;hp.local;192.168.1.30;631;
";
    let hosts = parse_avahi_output(avahi_raw);
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].display_name, "Servidor Escritorio");
    assert_eq!(hosts[0].hostname, "nas.local");
    assert_eq!(hosts[0].address, "192.168.1.20");
    assert_eq!(
        hosts[0].protocols,
        vec![NetworkProtocol::Smb, NetworkProtocol::Sftp]
    );

    // smbclient -g -L parser: filters IPC$/ADMIN$/hidden $ shares
    let smb_raw = "\
Disk|Documentos|Arquivos da equipe
Disk|Backup|Backups diarios
Disk|ADMIN$|Remote Admin
IPC|IPC$|Remote IPC
Printer|HP_Laser|Impressora
";
    let shares = parse_smbclient_shares(smb_raw, "192.168.1.20");
    assert_eq!(shares.len(), 2);
    assert_eq!(shares[0].name, "Documentos");
    assert_eq!(shares[0].comment, "Arquivos da equipe");
    assert_eq!(shares[1].name, "Backup");
}

#[test]
fn archive_name_cannot_be_a_path_or_special_component() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("input");
    fs::write(&source, "test").unwrap();
    for name in [
        ".",
        "..",
        " ../output ",
        r"..\output",
        r"sub\file",
        "foo\0bar",
    ] {
        let options = CompressionOptions {
            archive_name: Some(name.into()),
            ..Default::default()
        };
        let result = SevenZipIntegration::prepare_compression(
            std::slice::from_ref(&source),
            Some("7z".into()),
            &options,
        );
        assert!(
            matches!(result,Err(err) if err.kind()==std::io::ErrorKind::InvalidInput),
            "{name:?}"
        );
    }
    // Nome que já existe: o 7-Zip acrescentaria a seleção ao arquivo antigo.
    let ext = CompressionOptions::default().format.extension();
    fs::write(tmp.path().join(format!("pronto.{ext}")), "antigo").unwrap();
    let options = CompressionOptions {
        archive_name: Some("pronto".into()),
        ..Default::default()
    };
    let result = SevenZipIntegration::prepare_compression(
        std::slice::from_ref(&source),
        Some("7z".into()),
        &options,
    );
    assert!(matches!(result, Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists));
}
