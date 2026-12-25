//! Texto de documentos: DOCX, XLSX, PPTX e PDF.
use tempfile::TempDir;

use crate::common::{create_minimal_pdf, create_zip_package};
use gt_files::app::content_reader::{ContentReadError, TextContentReader, is_document_path};
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::ContentEncoding;

#[test]
fn word_text_leaves_metadata_and_styles_out() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn excel_reads_shared_inline_and_calculated_values() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
fn powerpoint_follows_slide_numbers_and_reads_notes() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn document_with_external_entities_is_refused() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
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
}

#[test]
fn pdf_text_is_extracted() {
    // O `pdftotext` é opcional no Windows e no macOS.
    if !cfg!(target_os = "linux")
        && std::process::Command::new("pdftotext")
            .arg("-v")
            .output()
            .is_err()
    {
        return;
    }
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let p_pdf = tmp.path().join("nota.pdf");
    create_minimal_pdf(&p_pdf, "GTSEARCHPDF2026 fornecedor");
    let pdf_text =
        TextContentReader::read(&p_pdf, true, ContentEncoding::Automatic, &cancel).unwrap();
    assert!(pdf_text.contains("GTSEARCHPDF2026"));
}
