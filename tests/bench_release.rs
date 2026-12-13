//! GT_BENCH_SRC is read-only. All writes are confined to a fresh temporary directory.
use gt_files::{
    controller::read_directory_parallel,
    file_operations::{CopyConflictMode, FileOperationService},
    operation_progress::CancelToken,
    search_query::{ContentSearchMode, SearchRequest},
    search_service::FileSearchService,
};
use std::{
    env,
    hash::{Hash, Hasher},
    path::PathBuf,
    time::Instant,
};
#[test]
#[ignore]
fn release_comparison() {
    let root = PathBuf::from(env::var_os("GT_BENCH_SRC").unwrap())
        .canonicalize()
        .unwrap();
    let work = PathBuf::from(env::var_os("GT_BENCH_WORK").unwrap())
        .canonicalize()
        .unwrap();
    assert!(!work.starts_with(&root));
    let mode = env::var("GT_CASE").unwrap();
    let mut req = SearchRequest {
        use_index: env::var_os("GT_INDEX").is_some(),
        search_subfolders: true,
        show_hidden: true,
        ..Default::default()
    };
    if let Ok(workers) = env::var("GT_BENCH_WORKERS") {
        req.content_workers = workers.parse().unwrap();
    }
    match mode.as_str() {
        "frequent" => {
            req.name_query = "*.*".into();
            req.contents_query = "no-undo".into();
            req.show_hidden = false;
            req.content_encoding = gt_files::search_query::ContentEncoding::AutoUtf8OrLatin1;
        }
        "literal" => req.contents_query = "cod-estabel".into(),
        "flex" => {
            req.contents_query = "cod-estabel".into();
            req.content_encoding = gt_files::search_query::ContentEncoding::AutoUtf8OrLatin1;
        }
        "rare" => req.contents_query = "GTfiles_ausente_279113".into(),
        "regex" => {
            req.contents_query = r"cod-estabel\s*=\s*['\x22]".into();
            req.contents_mode = ContentSearchMode::RegularExpression;
        }
        "name" => req.name_query = "*.p".into(),
        "list" | "copy" => {}
        _ => panic!(),
    }
    let tmp = tempfile::tempdir_in(&work).unwrap();
    let t = Instant::now();
    if mode == "copy" {
        let r = FileOperationService::copy::<fn(_)>(
            std::slice::from_ref(&root),
            tmp.path(),
            32,
            8,
            CancelToken::new(),
            1,
            CopyConflictMode::Rename,
            None,
        );
        let ms = t.elapsed().as_secs_f64() * 1000.;
        assert!(r.errors.is_empty() && !r.cancelled, "{:?}", r.errors);
        if env::var_os("GT_VERIFY").is_some() {
            check_files(&root, &tmp.path().join(root.file_name().unwrap()));
        }
        println!("RESULT {mode} {ms:.3} {} {}", r.processed, r.bytes);
    } else if mode == "list" {
        let v = read_directory_parallel(&root, true, &CancelToken::new()).unwrap();
        println!(
            "RESULT {mode} {:.3} {}",
            t.elapsed().as_secs_f64() * 1000.,
            v.len()
        );
    } else {
        let r = FileSearchService::search::<fn(_)>(&root, &req, CancelToken::new(), None).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.;
        assert!(!r.truncated && !r.cancelled);
        let mut files = r.files;
        files.sort_unstable_by(|a, b| a.full_path.cmp(&b.full_path));
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for f in &files {
            f.full_path.hash(&mut h);
            if let Some(m) = &f.content_matches {
                m.matching_lines.hash(&mut h);
                for l in &m.lines {
                    l.line_number.hash(&mut h);
                    l.text.hash(&mut h);
                    l.matches.hash(&mut h);
                }
            }
        }
        println!(
            "RESULT {mode} {ms:.3} {} {} {} {} {} {}",
            r.examined_files,
            files.len(),
            r.matching_lines,
            r.skipped_binary,
            r.errors,
            h.finish()
        );
    }
}

/// Separate untimed verification for the copy benchmark. Never follows links.
fn check_files(root: &std::path::Path, dest: &std::path::Path) {
    use rayon::prelude::*;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut todo = vec![root.to_owned()];
    let mut paths = Vec::new();
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let entry = e.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                todo.push(entry.path())
            } else if kind.is_file() {
                paths.push(entry.path())
            }
        }
    }
    paths.par_iter().for_each_init(
        || vec![0u8; 128 * 1024],
        |buf, p| {
            let mut digest = |path: &std::path::Path| {
                let mut file = std::fs::File::open(path).unwrap();
                let mut h = Sha256::new();
                loop {
                    let n = file.read(buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    h.update(&buf[..n])
                }
                h.finalize()
            };
            assert_eq!(digest(p), digest(&dest.join(p.strip_prefix(root).unwrap())));
        },
    );
    println!("SHA256 OK {}", paths.len());
}
