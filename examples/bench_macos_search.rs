//! Measure the GT Files content search engine on a tree of plain text files.
//! Usage: bench_macos_search FOLDER TOKEN
use std::env;
use std::error::Error;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use gt_files::app::search_service::FileSearchService;
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::search_query::{ContentSearchMode, SearchRequest};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [folder, token] = args.as_slice() else {
        return Err("Usage: bench_macos_search FOLDER TOKEN".into());
    };
    let root = Path::new(folder).canonicalize()?;
    let token = token.to_str().ok_or("Expected a UTF-8 search token")?;
    if !root.is_dir() || token.trim().is_empty() {
        return Err("Expected a directory and a nonempty search token".into());
    }

    let request = SearchRequest {
        contents_query: token.to_owned(),
        contents_mode: ContentSearchMode::Literal,
        match_case: false,
        search_subfolders: true,
        use_index: false,
        ..SearchRequest::default()
    };
    let cancel = CancelToken::new();
    let start = Instant::now();
    let result = FileSearchService::search::<fn(_)>(&root, &request, cancel, None)?;
    let elapsed_us = start.elapsed().as_micros();

    if result.errors != 0 || result.skipped_binary != 0 || result.truncated || result.cancelled {
        return Err(format!(
            "Incomplete search: errors={}, binary={}, truncated={}, cancelled={}",
            result.errors, result.skipped_binary, result.truncated, result.cancelled
        )
        .into());
    }
    let mut paths = Vec::with_capacity(result.files.len());
    for hit in &result.files {
        let path = hit.full_path.to_str().ok_or("Expected UTF-8 file paths")?;
        if path.contains(['\r', '\n']) {
            return Err("Cannot output a path containing a line break".into());
        }
        paths.push(path);
    }
    paths.sort_unstable();
    let mut out = io::stdout().lock();
    for path in &paths {
        writeln!(out, "{path}")?;
    }
    out.flush()?;
    eprintln!("GT_SEARCH elapsed_us={elapsed_us} hits={}", paths.len());
    Ok(())
}
