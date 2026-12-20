//! Pesquisa por conteúdo: o pré-filtro em bytes, os caminhos de leitura (arquivo inteiro na memória,
//! arquivo mapeado, leitura em blocos) e a fila em lotes têm de dar o mesmo resultado do motor
//! completo. Roda igual no Linux e no Windows.
use gt_files::app::find_text_worker::FindTextContentWorker;
use gt_files::app::search_service::FileSearchService;
use gt_files::core::models::ContentSearchSummary;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentEncoding, ContentSearchMode, SearchRequest};
use std::fs;
use tempfile::TempDir;

const KIB: usize = 1024;

/// Texto com acentos e linhas numeradas, com exatamente `size` bytes.
fn filler(size: usize) -> String {
    let mut text = String::with_capacity(size + 64);
    let mut n = 0u32;
    while text.len() < size {
        n += 1;
        text.push_str(&format!("linha {n} de texto com acentuação e número\n"));
    }
    while text.len() > size {
        text.pop();
    }
    // Se o corte caiu no meio de um caractere acentuado, completa com espaços.
    while text.len() < size {
        text.push(' ');
    }
    text
}

/// `insert` gravado por cima do texto a partir de `at` (o tamanho do arquivo não muda).
fn with_text_at(size: usize, at: usize, insert: &str) -> String {
    let mut bytes = filler(size).into_bytes();
    let line = format!("\n{insert}\n");
    let at = at.min(size - line.len());
    bytes[at..at + line.len()].copy_from_slice(line.as_bytes());
    // O corte pode ter partido um caractere acentuado vizinho: troca os restos por espaços.
    String::from_utf8_lossy(&bytes).replace('\u{FFFD}', " ")
}

fn search_both_ways(
    worker: &mut FindTextContentWorker,
    path: &std::path::Path,
) -> (
    Result<ContentSearchSummary, String>,
    Result<ContentSearchSummary, String>,
) {
    let cancel = CancelToken::new();
    worker.set_map_large_files(true);
    let mapped = worker.search_file(path, &cancel).map_err(|e| e.to_string());
    worker.set_map_large_files(false);
    let read = worker.search_file(path, &cancel).map_err(|e| e.to_string());
    (mapped, read)
}

#[test]
fn file_paths_agree_with_the_full_engine() {
    let tmp = TempDir::new().unwrap();
    let cancel = CancelToken::new();
    let path = tmp.path().join("caso.txt");
    // Tamanhos em volta dos limites: bloco do motor (64 KiB), mapeamento (128 KiB), buffer do
    // arquivo inteiro e fatia do pré-filtro (256 KiB).
    let sizes = [
        200,
        64 * KIB,
        128 * KIB - 1,
        128 * KIB,
        256 * KIB,
        256 * KIB + 1,
        700 * KIB,
    ];
    let needles: [(&str, bool, bool); 5] = [
        ("Agulha-42", true, false),
        ("agulha-42", false, false),
        ("notificação urgente", false, false),
        ("Notificação Urgente", true, false),
        ("agulha", false, true),
    ];
    let inserts = [
        "Agulha-42 aqui",
        "uma Notificação Urgente chegou",
        "a agulha sozinha",
        "agulhas juntas",
    ];

    for size in sizes {
        // Posições: sem o termo, começo, fim e atravessando cada limite.
        let mut spots = vec![None, Some(0), Some(size)];
        for edge in [64 * KIB, 128 * KIB, 256 * KIB, 512 * KIB] {
            if edge < size {
                spots.push(Some(edge - 5));
            }
        }
        for spot in spots {
            for insert in inserts {
                let content = match spot {
                    None => filler(size),
                    Some(at) => with_text_at(size, at, insert),
                };
                fs::write(&path, &content).unwrap();
                for (needle, match_case, whole_word) in needles {
                    let mut worker = FindTextContentWorker::with_options(
                        needle,
                        match_case,
                        whole_word,
                        ContentEncoding::Automatic,
                    )
                    .unwrap();
                    let expected = worker
                        .search_text(&content, &cancel)
                        .map_err(|e| e.to_string());
                    let (mapped, read) = search_both_ways(&mut worker, &path);
                    let case = format!(
                        "tamanho {size} posição {spot:?} texto {insert:?} termo {needle:?}"
                    );
                    assert_eq!(mapped, expected, "mapeado: {case}");
                    assert_eq!(read, expected, "lido: {case}");
                    if spot.is_none() {
                        assert_eq!(expected.unwrap().matching_lines, 0, "{case}");
                    }
                }
                if spot.is_none() {
                    break;
                }
            }
        }
    }
}

#[test]
fn binary_and_encoding_outcomes_hold_on_every_path() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("caso.bin");
    for size in [2 * KIB, 300 * KIB] {
        let text = with_text_at(size, size / 2, "aqui tem agulha");

        // Byte NUL depois do termo, e byte NUL sem o termo: binário nos dois casos.
        let mut nul_after = text.clone().into_bytes();
        nul_after.push(0);
        let mut nul_only = filler(size).into_bytes();
        nul_only[size / 3] = 0;
        // Latin-1: "ação" vira bytes que não são UTF-8.
        let (latin1, _, _) = encoding_rs::WINDOWS_1252.encode(&text);
        let plain = filler(size);
        let (latin1_without, _, _) = encoding_rs::WINDOWS_1252.encode(&plain);

        let mut strict =
            FindTextContentWorker::new("agulha", false, ContentEncoding::Automatic).unwrap();
        let mut flex =
            FindTextContentWorker::new("agulha", false, ContentEncoding::AutoUtf8OrLatin1).unwrap();

        for bytes in [&nul_after, &nul_only] {
            fs::write(&path, bytes).unwrap();
            let (mapped, read) = search_both_ways(&mut strict, &path);
            assert!(
                mapped.is_err() && read.is_err(),
                "NUL tem de dar binário (tamanho {size})"
            );
            assert_eq!(mapped, read);
        }

        fs::write(&path, &latin1).unwrap();
        let (mapped, read) = search_both_ways(&mut strict, &path);
        assert!(
            mapped.is_err() && read.is_err(),
            "Latin-1 com o termo, modo estrito (tamanho {size})"
        );
        let (mapped, read) = search_both_ways(&mut flex, &path);
        assert_eq!(mapped.as_ref().unwrap().matching_lines, 1);
        assert_eq!(mapped, read);

        // Sem o termo nos bytes não há o que achar em nenhuma codificação compatível com ASCII:
        // o arquivo é descartado sem erro, mesmo no modo estrito.
        fs::write(&path, &latin1_without).unwrap();
        for worker in [&mut strict, &mut flex] {
            let (mapped, read) = search_both_ways(worker, &path);
            assert_eq!(mapped.as_ref().unwrap().matching_lines, 0);
            assert_eq!(mapped, read);
        }
    }
}

#[test]
fn utf16_files_skip_the_byte_filter() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("utf16.txt");
    for size in [2 * KIB, 200 * KIB] {
        let text = with_text_at(size, size - 40, "fim com agulha");
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(&path, &bytes).unwrap();
        let mut worker =
            FindTextContentWorker::new("AGULHA", false, ContentEncoding::Automatic).unwrap();
        let (mapped, read) = search_both_ways(&mut worker, &path);
        assert_eq!(mapped.as_ref().unwrap().matching_lines, 1, "tamanho {size}");
        assert_eq!(mapped, read);
    }
}

#[test]
fn service_finds_every_file_across_batches() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    // Mais arquivos que um lote, em várias pastas, e um arquivo grande que fecha um lote sozinho.
    for dir in 0..5 {
        let sub = root.join(format!("pasta{dir}"));
        fs::create_dir(&sub).unwrap();
        for file in 0..70 {
            let body = if file % 2 == 0 {
                "linha um\ncom a agulha e ação\n"
            } else {
                "linha um\nsem nada\n"
            };
            fs::write(sub.join(format!("f{file}.txt")), body).unwrap();
        }
    }
    fs::write(
        root.join("grande.txt"),
        with_text_at(3 * KIB * KIB, 2 * KIB * KIB, "a AGULHA grande"),
    )
    .unwrap();

    let literal = SearchRequest {
        contents_query: "agulha".into(),
        contents_mode: ContentSearchMode::Literal,
        search_subfolders: true,
        content_workers: 4,
        ..Default::default()
    };
    let res = FileSearchService::search::<fn(_)>(root, &literal, CancelToken::new(), None).unwrap();
    assert_eq!(res.examined_files, 351);
    assert_eq!(res.files.len(), 5 * 35 + 1);
    assert_eq!(res.matching_lines, 5 * 35 + 1);
    assert_eq!(res.errors, 0);
    assert!(!res.cancelled && !res.truncated);

    // Booleano com termo ASCII em texto com acentos: só a caixa ASCII é ignorada, como no literal.
    let boolean = SearchRequest {
        contents_query: "AGULHA AND linha".into(),
        contents_mode: ContentSearchMode::Boolean,
        ..literal.clone()
    };
    let res = FileSearchService::search::<fn(_)>(root, &boolean, CancelToken::new(), None).unwrap();
    assert_eq!(res.files.len(), 5 * 35 + 1);
}

#[cfg(unix)]
#[test]
fn mapped_file_survives_truncation() {
    use gt_files::platform::fs_ops::MappedFile;
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("encolhe.txt");
    fs::write(&path, vec![b'x'; 1024 * KIB]).unwrap();
    let file = fs::File::open(&path).unwrap();
    let map = MappedFile::map(&file, 1024 * KIB as u64).expect("mapeamento");
    assert_eq!(map.bytes()[0], b'x');
    assert!(!map.faulted());

    // Outro programa encolhe o arquivo no meio da leitura: sem a proteção, o SIGBUS encerra o processo.
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(4 * KIB as u64)
        .unwrap();
    let tail: u64 = map.bytes()[512 * KIB..].iter().map(|&b| u64::from(b)).sum();
    assert_eq!(tail, 0, "a parte que sumiu é lida como zeros");
    assert!(map.faulted());

    // O mapeamento seguinte começa limpo e a pesquisa volta a funcionar.
    drop(map);
    let map = MappedFile::map(&file, 4 * KIB as u64).expect("mapeamento");
    assert_eq!(map.bytes().len(), 4 * KIB);
    assert!(!map.faulted());
}

#[test]
fn quick_preview_reuses_first_span_without_losing_other_words() {
    let cancel = CancelToken::new();
    let mut worker =
        FindTextContentWorker::with_options("ação", false, true, ContentEncoding::Automatic)
            .unwrap();
    let hits = worker
        .search_text(
            "antes\r\nreação AÇÃO ação!\r\nsem\nação\naçãoX\nação ação\n",
            &cancel,
        )
        .unwrap();
    assert_eq!(hits.matching_lines, 3);
    assert_eq!(
        hits.lines.iter().map(|l| l.line_number).collect::<Vec<_>>(),
        [2, 4, 6]
    );
    for (line, expected) in hits.lines.iter().zip([2, 1, 2]) {
        assert_eq!(line.matches.len(), expected);
        for &(s, e) in &line.matches {
            assert_eq!(line.text[s..e].to_lowercase(), "ação");
        }
    }
}

#[test]
fn parallel_hit_shards_preserve_names_counts_and_progress() {
    use std::sync::{Arc, Mutex};
    let tmp = TempDir::new().unwrap();
    for n in 0..512 {
        fs::write(
            tmp.path().join(format!("ação-{n}.p")),
            "no-undo no-undo\nNO-UNDO\n",
        )
        .unwrap();
    }
    let latest = Arc::new(Mutex::new(None));
    let sink = latest.clone();
    let req = SearchRequest {
        contents_query: "no-undo".into(),
        content_workers: 32,
        ..Default::default()
    };
    let result = FileSearchService::search(
        tmp.path(),
        &req,
        CancelToken::new(),
        Some(move |p| *sink.lock().unwrap() = Some(p)),
    )
    .unwrap();
    let progress = latest.lock().unwrap().take().unwrap();
    assert_eq!(progress.found_files, 512);
    assert_eq!(progress.matching_lines, 1024);
    assert_eq!(result.matching_lines, 1024);
    let mut names = std::collections::HashSet::new();
    for file in result.files {
        assert_eq!(
            file.full_path.file_name().unwrap().to_str().unwrap(),
            file.name
        );
        assert!(names.insert(file.name));
        assert_eq!(
            file.content_matches.unwrap().lines[0].matches,
            [(0, 7), (8, 15)]
        );
    }
    assert_eq!(names.len(), 512);
}

#[cfg(target_os = "macos")]
#[test]
fn finder_hidden_files_and_subtrees_follow_the_search_and_export_setting() {
    use gt_files::app::controller::ExplorerController;
    use gt_files::app::search_service::export_directory_tree;
    use std::os::fd::AsRawFd;
    use std::time::{Duration, Instant};

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("dados");
    let hidden_folder = root.join("pasta");
    fs::create_dir_all(&hidden_folder).unwrap();
    let hidden_file = root.join("oculto.txt");
    for path in [
        root.join("visivel.txt"),
        hidden_file.clone(),
        hidden_folder.join("interno.txt"),
    ] {
        fs::write(path, "agulha").unwrap();
    }
    for path in [hidden_file, hidden_folder] {
        let file = fs::File::open(path).unwrap();
        // SAFETY: descritor aberto de um item criado apenas para este teste.
        assert_eq!(
            unsafe { libc::fchflags(file.as_raw_fd(), libc::UF_HIDDEN) },
            0
        );
    }

    let mut ctrl = ExplorerController::new();
    ctrl.state.active_tab_mut().current_path = root.clone();
    ctrl.state.settings.search_subfolders = true;
    for show_hidden in [false, true] {
        let expected = if show_hidden { 3 } else { 1 };
        ctrl.state.show_hidden = show_hidden;
        ctrl.set_search_text("*.txt".into());
        let start = Instant::now();
        while !ctrl.poll_events().1.directory_loaded {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(ctrl.state.all_items.len(), expected);
        assert!(
            ctrl.state
                .all_items
                .iter()
                .any(|item| item.name == "visivel.txt")
        );

        let request = SearchRequest {
            contents_query: "agulha".into(),
            search_subfolders: true,
            show_hidden,
            ..Default::default()
        };
        let result =
            FileSearchService::search::<fn(_)>(&root, &request, CancelToken::new(), None).unwrap();
        assert_eq!(result.files.len(), expected);
        assert!(result.files.iter().any(|item| item.name == "visivel.txt"));
        let stats =
            export_directory_tree(&root, &tmp.path().join("lista.txt"), show_hidden).unwrap();
        assert_eq!(stats.files, expected as u64);
        assert_eq!(stats.folders, u64::from(show_hidden));
    }
}

#[test]
fn whole_word_respects_the_character_before_the_overlap() {
    let cancel = CancelToken::new();
    for case in [true, false] {
        for word in ["needle", "baú"] {
            let mut worker =
                FindTextContentWorker::with_options(word, case, true, ContentEncoding::Automatic)
                    .unwrap();
            // O começo dos últimos 128 caracteres vira o início da janela seguinte.
            let suffix = format!("{word} {}", "x".repeat(127 - word.chars().count()));
            let prefix = "x".repeat(64 * KIB - suffix.len());
            let text = format!("{prefix}{suffix}\r\n{word}\n");
            let summary = worker.search_text(&text, &cancel).unwrap();
            assert_eq!(summary.matching_lines, 1, "{word} case={case}");
            assert_eq!(summary.lines[0].line_number, 2);
        }
    }
}

#[test]
fn boolean_unicode_offsets_and_counts_agree_across_the_preview_limit() {
    use gt_files::core::search_query::{CompiledSearchQuery, MAX_PREVIEW_LINES};
    let request = SearchRequest {
        contents_mode: ContentSearchMode::Boolean,
        contents_query: "si OR other OR foo".into(),
        ..Default::default()
    };
    let query = CompiledSearchQuery::compile(&request).unwrap();
    let text = "éſı 😀 si sI ſı\r\n".repeat(MAX_PREVIEW_LINES + 2);
    assert!(query.matches_content("ſı"));
    let summary = query.extract_content_preview(&text).unwrap();
    assert_eq!(summary.matching_lines, MAX_PREVIEW_LINES as u64 + 2);
    assert_eq!(summary.lines.len(), MAX_PREVIEW_LINES);
    assert!(summary.preview_truncated);
    let first = &summary.lines[0];
    let highlights: Vec<_> = first
        .matches
        .iter()
        .map(|&(s, e)| &first.text[s..e])
        .collect();
    assert_eq!(highlights, ["ſı", "si", "sI", "ſı"]);

    let only_special = "ſı\n".repeat(MAX_PREVIEW_LINES + 1);
    let summary = query.extract_content_preview(&only_special).unwrap();
    assert_eq!(summary.matching_lines, MAX_PREVIEW_LINES as u64 + 1);
    assert_eq!(summary.lines.len(), MAX_PREVIEW_LINES);
    assert!(summary.preview_truncated);
}

#[test]
fn unsupported_xml_label_is_not_a_binary_or_decoding_error() {
    use gt_files::app::content_reader::{
        ContentReadError, TextContentReader, is_binary_skip_error,
    };
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("unknown.xml");
    fs::write(&path, "<?xml version='1.0' encoding='invalid bytes' ?><a/>").unwrap();
    let err = TextContentReader::read(
        &path,
        false,
        ContentEncoding::AutoUtf8OrLatin1,
        &CancelToken::new(),
    )
    .unwrap_err();
    assert!(matches!(err, ContentReadError::NotSupported(_)));
    assert!(!is_binary_skip_error(&err));
}
