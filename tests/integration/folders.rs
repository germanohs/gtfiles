//! Pastas: ordem, estatísticas, lista exportada, aviso de mudança e caminhos.
use jiff::Timestamp;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

use crate::common::symlink;
use gt_files::app::export::export_directory_tree;
use gt_files::app::folder_stats::{FolderScanState, FolderStatisticsService};
use gt_files::core::models::{ExplorerItem, Place, SortColumn, sort_indices, sort_places_ci};
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::paths::{
    detect_paste_conflicts, expand_user_path_with_home, parse_uri_list, paths_to_uri_list,
};
use gt_files::platform::fs_ops::safe_rename;
use gt_files::platform::paths::home_dir;

#[test]
fn folder_statistics_service_workers_and_circular_symlink() {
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
fn export_directory_tree_recursive_sorted_and_symlink_safe() {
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn watch_detects_external_create() {
    let temp = TempDir::new().unwrap();
    let mut w =
        gt_files::app::directory::Watch::start(temp.path()).expect("watch on temporary directory");
    assert!(!w.changed());
    fs::write(temp.path().join("x"), b"x").unwrap();
    assert!(w.changed());
}

#[test]
fn folders_come_before_files_in_any_order() {
    let items = vec![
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
    let mut order = [0, 1];
    sort_indices(&items, &mut order, SortColumn::Size, false);
    assert_eq!(order, [1, 0], "a pasta vem antes do arquivo maior");
}

#[test]
fn sort_places_ci_alphabetical_case_insensitive() {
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
fn uri_list_keeps_spaces_and_accents() {
    let paths = vec![
        PathBuf::from("/tmp/Pasta ação/nota fiscal.xml"),
        PathBuf::from("/tmp/simples.txt"),
    ];
    let uri_list = paths_to_uri_list(&paths);
    assert_eq!(parse_uri_list(&uri_list), paths);
    assert_eq!(parse_uri_list(&format!("copy\n{uri_list}")), paths);
}

#[test]
fn tilde_becomes_the_personal_folder() {
    assert!(expand_user_path_with_home("~", &home_dir()).is_absolute());
}

#[test]
fn rename_and_paste_conflicts() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("a.txt");
    let b = tmp.path().join("b.txt");
    fs::write(&a, "1").unwrap();
    safe_rename(&a, &b).unwrap();
    assert!(!a.exists() && b.is_file());
    let conflicts = detect_paste_conflicts(std::slice::from_ref(&b), tmp.path());
    assert_eq!(conflicts, vec!["b.txt".to_string()]);
}
