//! Compactar e extrair com o 7-Zip.
use std::fs;
use std::path::Path;
use tempfile::TempDir;

use gt_files::app::archive::{CompressionFormat, CompressionOptions, SevenZipIntegration};
use gt_files::core::operation_progress::CancelToken;

#[test]
fn selection_is_compressed_and_extracted_intact() {
    let Ok(exe) = SevenZipIntegration::find_executable() else {
        return; // O 7-Zip pode não estar instalado.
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
}

#[test]
fn archive_names_are_recognized() {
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
}

#[test]
fn existing_archive_is_never_appended_to() {
    let tmp = TempDir::new().unwrap();
    let source = tmp.path().join("input");
    fs::write(&source, "test").unwrap();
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
