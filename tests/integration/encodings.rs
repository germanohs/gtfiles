//! Codificações de texto e a separação entre texto e binário.
use std::fs;
use std::path::Path;
use tempfile::TempDir;

use gt_files::app::content_reader::{ContentReadError, TextContentReader};
use gt_files::app::find_text_worker::FindTextContentWorker;
use gt_files::app::search_service::FileSearchService;
use gt_files::core::binary_filter::{
    KNOWN_BINARY_EXTENSIONS, count_disallowed_utf8_controls, has_binary_magic,
    is_known_binary_extension, is_skippable_binary_extension,
};
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentEncoding, SearchRequest};

#[test]
fn unicode_files_are_decoded_with_or_without_a_mark() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn xml_declaration_sets_the_encoding() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn binary_and_invalid_utf8_are_rejected() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn latin1_is_read_and_searched() {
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
}

#[test]
fn ibm850_is_read_and_searched() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();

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
fn decoder_handles_all_split_points_and_rejects_truncation() {
    use gt_files::app::content_reader::{ResolvedEncoding::*, StrictStreamDecoder};
    let text = "Aç😀漢字\r\nó🙂";
    for (encoding, bytes) in [
        (Utf8, text.as_bytes().to_vec()),
        (
            Utf16Le,
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ),
        (
            Utf16Be,
            text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        ),
        (
            Utf32Le,
            text.chars()
                .flat_map(|c| (c as u32).to_le_bytes())
                .collect(),
        ),
        (
            Utf32Be,
            text.chars()
                .flat_map(|c| (c as u32).to_be_bytes())
                .collect(),
        ),
    ] {
        for a in 0..=bytes.len() {
            for b in a..=bytes.len() {
                let mut decoder = StrictStreamDecoder::new(encoding);
                let mut out = String::new();
                decoder.decode_chunk(&bytes[..a], false, &mut out).unwrap();
                decoder.decode_chunk(&bytes[a..b], false, &mut out).unwrap();
                decoder.decode_chunk(&bytes[b..], true, &mut out).unwrap();
                assert_eq!(out, text, "{encoding:?} {a} {b}");
                assert!(decoder.has_no_carry());
            }
        }
        for width in 1..=4 {
            let mut decoder = StrictStreamDecoder::new(encoding);
            let mut out = String::new();
            for chunk in bytes[..bytes.len() - 1].chunks(width) {
                decoder.decode_chunk(chunk, false, &mut out).unwrap();
            }
            assert!(!decoder.has_no_carry());
            assert!(decoder.decode_chunk(&[], true, &mut out).is_err());
        }
    }
    for (encoding, invalid) in [
        (Utf16Le, [0, 0xd8, 0x41, 0]),
        (Utf16Be, [0xdc, 0, 0, 0x41]),
        (Utf32Le, [0, 0xd8, 0, 0]),
        (Utf32Be, [0, 0x11, 0, 0]),
    ] {
        for split in 0..=invalid.len() {
            let mut decoder = StrictStreamDecoder::new(encoding);
            let mut out = String::new();
            let result = decoder
                .decode_chunk(&invalid[..split], false, &mut out)
                .and_then(|_| decoder.decode_chunk(&invalid[split..], true, &mut out));
            assert!(result.is_err(), "{encoding:?} {split}");
        }
    }
}

#[test]
fn binary_extensions_make_an_exception_for_searched_documents() {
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
}

#[test]
fn binary_signatures_do_not_include_unicode_marks() {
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
}

#[test]
fn control_characters_are_counted_but_color_codes_are_not() {
    let (chars, ctrl) = count_disallowed_utf8_controls("Ação\r\n\tOK\x07\u{0085}");
    assert_eq!(chars, 11);
    assert_eq!(ctrl, 2); // \x07 e C1 U+0085
    // ESC de logs coloridos (ANSI) conta como texto, no caminho ASCII e no misto.
    assert_eq!(count_disallowed_utf8_controls("\x1b[31mERRO\x1b[0m").1, 0);
    assert_eq!(count_disallowed_utf8_controls("\x1b[31mAção\x1b[0m").1, 0);
}
