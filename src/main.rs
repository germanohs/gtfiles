use jiff::ZonedDateTime;
use std::fs;
use std::panic;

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

fn main() {
    install_panic_hook();

    #[cfg(feature = "gui")]
    {
        if let Err(err) = gt_files::gui::run() {
            eprintln!(
                "{}",
                gt_files::tf!(
                    "Falha ao iniciar a interface gráfica: {err}",
                    "Failed to start the graphical interface: {err}"
                )
            );
            std::process::exit(1);
        }
    }

    #[cfg(not(feature = "gui"))]
    {
        eprintln!("GT Files compilado sem interface (habilite a feature `gui`).");
        std::process::exit(1);
    }
}
