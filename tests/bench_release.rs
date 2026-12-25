//! GT_BENCH_SRC is read-only. All writes are confined to a fresh temporary directory.
//! For GT_CASE=copy, GT_BENCH_SCANNERS and GT_BENCH_WORKERS default to 32 and 8.
//! GT_BENCH_CONTINUOUS=1 enables early writeback on Linux.
//! GT_BENCH_FLUSH adds a separate time through sync_data on all copied files.
//! GT_BENCH_FLUSH=parallel initializes the Rayon pool before timing the copy.
//! COPY_LIST_MS and COPY_FDATASYNC_MS show the two costs after return.
//! GT_BENCH_SELECTION=1 selects each file in a flat source directory individually.
use std::env;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use gt_files::app::directory::read_directory_parallel;
use gt_files::app::file_operations::{CopyConflictMode, FileOperationService};
use gt_files::app::search_service::FileSearchService;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentSearchMode, SearchRequest};
use gt_files::core::settings::OperationProfile;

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
    let workers = env::var("GT_BENCH_WORKERS")
        .ok()
        .map(|n| n.parse().unwrap());
    if let Some(workers) = workers {
        req.content_workers = workers;
    }
    match mode.as_str() {
        "frequent" => {
            req.name_query = "*.*".into();
            req.contents_query = "no-undo".into();
            req.show_hidden = false;
            req.content_encoding = gt_files::core::search_query::ContentEncoding::AutoUtf8OrLatin1;
        }
        "literal" => req.contents_query = "cod-estabel".into(),
        "flex" => {
            req.contents_query = "cod-estabel".into();
            req.content_encoding = gt_files::core::search_query::ContentEncoding::AutoUtf8OrLatin1;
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
    let scanners = env::var("GT_BENCH_SCANNERS").map_or(32, |n| n.parse().unwrap());
    let selection =
        (mode == "copy" && env::var("GT_BENCH_SELECTION").as_deref() == Ok("1")).then(|| {
            let mut files: Vec<_> = root
                .read_dir()
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    assert!(entry.file_type().unwrap().is_file());
                    entry.path()
                })
                .collect();
            files.sort();
            assert!(!files.is_empty());
            files
        });
    #[cfg(target_os = "linux")]
    let flush = env::var_os("GT_BENCH_FLUSH");
    #[cfg(target_os = "linux")]
    if mode == "copy" && flush.as_deref() == Some(std::ffi::OsStr::new("parallel")) {
        println!("COPY_SYNC_WORKERS {}", rayon::current_num_threads());
    }
    let t = Instant::now();
    if mode == "copy" {
        let service = FileOperationService {
            profile: OperationProfile {
                scanners,
                workers: workers.unwrap_or(8),
                refresh_interval_seconds: 1,
            },
            continuous_write: env::var("GT_BENCH_CONTINUOUS").as_deref() == Ok("1"),
        };
        let r = service.copy_to::<fn(_)>(
            selection.as_deref().unwrap_or(std::slice::from_ref(&root)),
            tmp.path(),
            CancelToken::new(),
            CopyConflictMode::Rename,
            None,
        );
        let ms = t.elapsed().as_secs_f64() * 1000.;
        assert!(r.errors.is_empty() && !r.cancelled, "{:?}", r.errors);
        let p = &r.final_progress;
        assert_eq!(p.completed_files, p.total_files);
        assert_eq!(p.completed_directories, p.total_directories);
        assert_eq!(p.completed_bytes, p.total_bytes);
        assert_eq!(p.in_flight_bytes, 0);
        assert_eq!(p.percent(), 100.0);
        if p.total_files > 0 {
            let limit = (p.total_files as usize).min(service.profile.workers.max(1));
            assert!((1..=limit).contains(&p.copy_workers.unwrap()));
        }
        let dest = if let Some(files) = selection {
            assert_eq!(r.created.len(), files.len());
            tmp.path().to_owned()
        } else {
            tmp.path().join(root.file_name().unwrap())
        };
        #[cfg(target_os = "linux")]
        if let Some(flush) = flush {
            let list_start = Instant::now();
            let paths = files_under(&dest);
            assert_eq!(paths.len() as u64, p.completed_files);
            let sync_start = Instant::now();
            let sync = |path| std::fs::File::open(path).unwrap().sync_data().unwrap();
            if flush == "parallel" {
                use rayon::prelude::*;
                paths.into_par_iter().for_each(sync);
            } else {
                paths.into_iter().for_each(sync);
            }
            let end = Instant::now();
            let elapsed = |start| end.duration_since(start).as_secs_f64() * 1000.;
            println!("COPY_SYNC_MS {:.3}", elapsed(t));
            println!(
                "COPY_LIST_MS {:.3}",
                elapsed(list_start) - elapsed(sync_start)
            );
            println!("COPY_FDATASYNC_MS {:.3}", elapsed(sync_start));
        }
        println!("COPY_WORKERS {}", p.copy_workers.unwrap_or(0));
        if env::var_os("GT_VERIFY").is_some() {
            check_files(&root, &dest);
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

/// GT_BENCH_SRC must contain one dense file of at least 256 MiB on another
/// local filesystem. GT_BENCH_WORK must be an existing Btrfs directory.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires two local filesystems and a large input"]
fn large_btrfs_interruption_preserves_both_paths() {
    use gt_files::app::file_operations::{
        PlannedFile, capture_destination_file, copy_planned_file,
    };
    use gt_files::core::file_snapshot::FileSnapshot;
    use gt_files::platform::{copier::NativeCopier, fs_ops::is_btrfs};
    use std::{fs, io};
    let root = PathBuf::from(env::var_os("GT_BENCH_SRC").unwrap())
        .canonicalize()
        .unwrap();
    let work = PathBuf::from(env::var_os("GT_BENCH_WORK").unwrap())
        .canonicalize()
        .unwrap();
    assert!(!work.starts_with(&root) && is_btrfs(&work));
    let paths = files_under(&root);
    assert_eq!(paths.len(), 1);
    let source = &paths[0];
    let snapshot = FileSnapshot::from_metadata(&fs::metadata(source).unwrap());
    assert!(snapshot.len >= 256 << 20);
    for continuous in [false, true] {
        for replace in [false, true] {
            let dir = tempfile::tempdir_in(&work).unwrap();
            let target = dir.path().join("output");
            if replace {
                fs::write(&target, b"previous").unwrap();
            }
            let plan = PlannedFile {
                source: source.clone(),
                target: Some(target.clone()),
                snapshot,
                conflict_mode: CopyConflictMode::Replace,
                existing_target: capture_destination_file(&target).unwrap(),
            };
            let mut copier = NativeCopier::new();
            copier.parallel_ranges = true;
            copier.continuous_write = continuous;
            for fail in [false, true] {
                let token = CancelToken::new();
                let mut calls = 0;
                let err = copy_planned_file(&plan, &mut copier, &token, &mut |bytes| {
                    assert_eq!(bytes, 2 << 20);
                    calls += 1;
                    if !fail {
                        token.cancel();
                    } else if calls == 2 {
                        return Err(io::Error::from_raw_os_error(libc::ENOSPC));
                    }
                    Ok(())
                })
                .unwrap_err();
                if fail {
                    assert_eq!(err.raw_os_error(), Some(libc::ENOSPC));
                } else {
                    assert_eq!(err.kind(), io::ErrorKind::Interrupted);
                }
                assert_eq!(calls, if fail { 2 } else { 1 });
                assert_eq!(
                    fs::read_dir(dir.path()).unwrap().count(),
                    usize::from(replace)
                );
                if replace {
                    assert_eq!(fs::read(&target).unwrap(), b"previous");
                }
                let current = FileSnapshot::from_metadata(&fs::metadata(source).unwrap());
                assert!(current.matches_content(&snapshot));
            }
        }
    }
}

/// A failed file in a parallel selection must never appear in the undo list.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a flat folder of large files and a separate Btrfs destination"]
fn large_btrfs_batch_only_commits_completed_files() {
    use gt_files::platform::fs_ops::is_btrfs;
    use std::fs;
    let root = PathBuf::from(env::var_os("GT_BENCH_SRC").unwrap())
        .canonicalize()
        .unwrap();
    let work = PathBuf::from(env::var_os("GT_BENCH_WORK").unwrap())
        .canonicalize()
        .unwrap();
    assert!(!work.starts_with(&root) && is_btrfs(&work));
    let paths = files_under(&root);
    assert!(paths.len() >= 2 && paths.iter().all(|p| p.parent() == Some(root.as_path())));
    let blocked = &paths[1];
    let lock = fs::File::open(blocked).unwrap();
    lock.try_lock().unwrap();
    for continuous_write in [false, true] {
        let tmp = tempfile::tempdir_in(&work).unwrap();
        let old = tmp.path().join(blocked.file_name().unwrap());
        fs::write(&old, b"previous").unwrap();
        let service = FileOperationService {
            profile: OperationProfile {
                scanners: 4,
                workers: 8,
                refresh_interval_seconds: 1,
            },
            continuous_write,
        };
        let r = service.copy_to::<fn(_)>(
            &paths,
            tmp.path(),
            CancelToken::new(),
            CopyConflictMode::Replace,
            None,
        );
        assert!(!r.cancelled);
        assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
        assert_eq!(fs::read(&old).unwrap(), b"previous");
        let p = &r.final_progress;
        assert_eq!(p.completed_files + 1, paths.len() as u64);
        assert_eq!(
            p.completed_bytes + lock.metadata().unwrap().len(),
            p.total_bytes
        );
        assert_eq!(p.in_flight_bytes, 0);
        assert!(p.percent() < 100.0);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), paths.len());
        assert_eq!(r.created.len(), paths.len() - 1);
        for src in &paths {
            assert!(src.is_file());
            let dst = tmp.path().join(src.file_name().unwrap());
            assert_eq!(r.created.contains(&(src.clone(), dst)), src != blocked);
        }
    }
}

fn files_under(root: &std::path::Path) -> Vec<PathBuf> {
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
    paths
}

/// Separate untimed verification for the copy benchmark. Never follows links.
fn check_files(root: &std::path::Path, dest: &std::path::Path) {
    use rayon::prelude::*;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let paths = files_under(root);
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
