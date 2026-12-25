//! Inglês ativo. Fica em arquivo próprio (processo próprio) porque o idioma é global e os
//! outros testes contam com o português.
use gt_files::app::content_reader::{ContentReadError, is_binary_skip_error};
use gt_files::core::models::{directory_counts, format_integer, format_size, is_directory_counts};
use gt_files::i18n::{self, Lang};
use gt_files::{t, tf};

#[test]
fn english_texts_numbers_and_error_markers() {
    assert_eq!(t!("Copiar", "Copy"), "Copiar");
    assert_eq!(format_size(1536), "1,5 KB");
    // Perto da troca de unidade o arredondamento não pode mostrar "1.024,0 KB".
    assert_eq!(format_size(1_048_524), "1.023,9 KB");
    assert_eq!(format_size(1_048_575), "1,0 MB");
    assert_eq!(format_size((1 << 30) - 1), "1,00 GB");
    // Singular só com 1; o status de contagem é reconhecido, com aviso acrescentado não.
    assert_eq!(directory_counts(1, 0), "1 pasta · 0 arquivos");
    assert_eq!(directory_counts(2, 1_234), "2 pastas · 1.234 arquivos");
    assert!(is_directory_counts(&directory_counts(1, 1)));
    assert!(!is_directory_counts(
        "1 pasta · 2 arquivos · 3 falhas de leitura"
    ));
    assert!(!is_directory_counts("Pesquisando…"));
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
    assert_eq!(format_size(1_048_524), "1,023.9 KB");
    assert_eq!(format_size(1_048_575), "1.0 MB");
    assert_eq!(directory_counts(1, 1), "1 folder · 1 file");
    assert!(is_directory_counts(&directory_counts(3, 0)));
    // Status gravado antes de trocar o idioma continua reconhecido.
    assert!(is_directory_counts("2 pastas · 1 arquivo"));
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
