//! Inglês ativo. Fica em arquivo próprio (processo próprio) porque o idioma é global e os
//! outros testes contam com o português.
use gt_files::content_reader::{binary_file_error, invalid_encoding_error, is_binary_skip_error, is_encoding_invalid_error};
use gt_files::i18n::{self, Lang};
use gt_files::models::{format_integer, format_size};
use gt_files::{t, tf};

#[test]
fn english_texts_numbers_and_error_markers() {
    assert_eq!(t!("Copiar", "Copy"), "Copiar");
    assert_eq!(format_size(1536), "1,5 KB");
    assert!(is_binary_skip_error(&binary_file_error()));

    i18n::set(Lang::En);
    let n = 3;
    assert_eq!(t!("Copiar", "Copy"), "Copy");
    assert_eq!(tf!("{n} itens", "{n} items"), "3 items");
    assert_eq!(tf!("{} de {}", "{} of {}", 1, n), "1 of 3");
    assert_eq!(format_integer(1_234_567), "1,234,567");
    assert_eq!(format_size(1536), "1.5 KB");
    // Os erros de arquivo binário são reconhecidos pelo texto: tem de valer nas duas línguas.
    assert!(is_binary_skip_error(&binary_file_error()));
    assert!(is_binary_skip_error(&invalid_encoding_error()));
    assert!(is_encoding_invalid_error(&invalid_encoding_error()));
}
