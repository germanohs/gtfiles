//! Inglês ativo. Fica em arquivo próprio (processo próprio) porque o idioma é global e os
//! outros testes contam com o português.
use gt_files::app::content_reader::{ContentReadError, is_binary_skip_error};
use gt_files::core::models::{format_integer, format_size};
use gt_files::i18n::{self, Lang};
use gt_files::{t, tf};

#[test]
fn english_texts_numbers_and_error_markers() {
    assert_eq!(t!("Copiar", "Copy"), "Copiar");
    assert_eq!(format_size(1536), "1,5 KB");
    let binary = ContentReadError::BinaryFile;
    assert!(is_binary_skip_error(&binary));
    assert!(binary.to_string().contains("dados binários"));

    i18n::set(Lang::En);
    let n = 3;
    assert_eq!(t!("Copiar", "Copy"), "Copy");
    assert_eq!(tf!("{n} itens", "{n} items"), "3 items");
    assert_eq!(tf!("{} de {}", "{} of {}", 1, n), "1 of 3");
    assert_eq!(format_integer(1_234_567), "1,234,567");
    assert_eq!(format_size(1536), "1.5 KB");
    assert!(binary.to_string().contains("binary data"));
    assert!(is_binary_skip_error(&binary));
    let invalid = ContentReadError::InvalidEncoding;
    assert!(invalid.to_string().contains("invalid bytes"));
    assert!(is_binary_skip_error(&invalid));
    // Uma mensagem arbitrária ou um nome de codificação pode reproduzir o texto do erro.
    assert!(!is_binary_skip_error(&ContentReadError::NotSupported(
        invalid.to_string()
    )));
}
