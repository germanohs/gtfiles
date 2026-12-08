// No Windows, o executável de uso (release) não abre uma janela de console junto.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use jiff::ZonedDateTime;
use std::fs;
use std::panic;

#[cfg(target_os = "linux")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn install_panic_hook() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let log_path = gt_files::app::settings_store::error_log_path();
        if let Some(parent) = log_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let timestamp = ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%:z");
        let report = format!("{timestamp}\n{info}\n");
        let _ = fs::write(&log_path, &report);
        eprintln!(
            "{}",
            gt_files::tf!(
                "O GT Files encontrou um erro inesperado.\nDiagnóstico salvo em: {}\n{}",
                "GT Files hit an unexpected error.\nDiagnostics saved to: {}\n{}",
                log_path.display(),
                report
            )
        );
        default_hook(info);
    }));
}

#[cfg(windows)]
fn maybe_run_elevated_job() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--elevated-job"
            && let Some(job_file) = args.next()
        {
            let Ok(raw) = fs::read_to_string(&job_file) else {
                return Some(2);
            };
            let Ok(spec) =
                serde_json::from_str::<gt_files::platform::windows::elevation::ElevatedJobSpec>(&raw)
            else {
                return Some(3);
            };
            let cancel = gt_files::core::operation_progress::CancelToken::new();
            let res = match spec.action.as_str() {
                "copy" => {
                    let Some(dest) = spec.dest_dir else {
                        return Some(4);
                    };
                    let mode = if spec.replace {
                        gt_files::core::file_snapshot::CopyConflictMode::Replace
                    } else {
                        gt_files::core::file_snapshot::CopyConflictMode::Rename
                    };
                    gt_files::app::file_operations::FileOperationService::copy(
                        &spec.sources,
                        &dest,
                        32,
                        8,
                        cancel,
                        1,
                        mode,
                        None::<fn(gt_files::core::operation_progress::OperationProgress)>,
                    )
                }
                "delete" => gt_files::app::file_operations::FileOperationService::delete(
                    &spec.sources,
                    32,
                    8,
                    cancel,
                    1,
                    None::<fn(gt_files::core::operation_progress::OperationProgress)>,
                ),
                _ => return Some(5),
            };
            return Some(if res.errors.is_empty() && !res.cancelled { 0 } else { 1 });
        }
    }
    None
}

fn main() {
    install_panic_hook();

    #[cfg(windows)]
    if let Some(code) = maybe_run_elevated_job() {
        std::process::exit(code);
    }

    #[cfg(feature = "gui")]
    {
        if let Err(err) = gt_files::gui::run() {
            eprintln!("{}", gt_files::tf!("Falha ao iniciar a interface gráfica: {err}", "Failed to start the graphical interface: {err}"));
            std::process::exit(1);
        }
    }

    #[cfg(not(feature = "gui"))]
    {
        eprintln!("GT Files compilado sem interface (habilite a feature `gui`).");
        std::process::exit(1);
    }
}
