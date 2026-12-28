//! CARGO_TARGET_DIR=target/bench GT_NO_BUMP=1 cargo test --release --locked --no-default-features --test bench_permissions -- --ignored --nocapture
//! Cria uma árvore privada no diretório temporário. Usa o mesmo alocador do aplicativo.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

use gt_files::app::file_operations::{
    FileOperationService, PermissionBits, PermissionChange, PermissionTarget,
};
use gt_files::core::operation_progress::CancelToken;
use gt_files::core::settings::OperationProfile;
use tempfile::tempdir;

#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Mede a varredura e a escrita juntas. Cada rodada altera de fato todos os
/// arquivos, alternando também qual configuração roda primeiro em cada par.
#[test]
#[ignore = "cria 32.768 arquivos temporários e mede alterações com 1 e 8 threads"]
fn bench_permissoes_recursivas() {
    let dir = tempdir().unwrap();
    for i in 0..128 {
        let sub = dir.path().join(i.to_string());
        fs::create_dir(&sub).unwrap();
        for j in 0..256 {
            fs::write(sub.join(j.to_string()), "").unwrap();
        }
    }
    let root = dir.path();
    let targets =
        [
            PermissionTarget::from_metadata(root.to_owned(), &fs::symlink_metadata(root).unwrap())
                .unwrap(),
        ];
    let sample = root.join("127/255");
    let cancel = CancelToken::new();
    let mut timings = [Vec::new(), Vec::new()];
    eprintln!("par,threads,modo,arquivos,ms");
    for pair in 0..=8 {
        let order = if pair % 2 == 1 { [1, 8] } else { [8, 1] };
        for (workers, value) in order.into_iter().zip([0o600, 0o640]) {
            let svc = FileOperationService {
                profile: OperationProfile {
                    scanners: workers,
                    workers,
                    refresh_interval_seconds: 1,
                },
                continuous_write: false,
            };
            let edit = PermissionChange {
                files: PermissionBits { mask: 0o777, value },
                recursive: true,
                ..Default::default()
            };
            let start = Instant::now();
            let r = svc.change_permissions(&targets, edit, &cancel, None);
            let elapsed = start.elapsed();
            assert!(r.errors.is_empty(), "{:?}", r.errors);
            assert_eq!(r.processed, 32_768);
            assert_eq!(
                fs::metadata(&sample).unwrap().permissions().mode() & 0o777,
                value
            );
            if pair > 0 {
                let ms = elapsed.as_secs_f64() * 1000.0;
                timings[usize::from(workers > 1)].push(ms);
                eprintln!("{pair},{workers},{value:o},{},{ms:.3}", r.processed);
            }
        }
    }
    for sub in fs::read_dir(root).unwrap() {
        for file in fs::read_dir(sub.unwrap().path()).unwrap() {
            assert_eq!(
                file.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o640
            );
        }
    }
    let [one, eight] = timings.map(|mut samples| {
        samples.sort_unstable_by(f64::total_cmp);
        (samples[3] + samples[4]) / 2.0
    });
    eprintln!(
        "Mediana de {one:.2} ms com 1 thread e {eight:.2} ms com 8 threads ({:.2}×)",
        one / eight
    );
}
