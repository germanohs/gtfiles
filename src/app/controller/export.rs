//! Exportação de resultados de pesquisa e de listas de pastas.
use std::path::PathBuf;
use std::sync::Arc;

use super::ExplorerController;
use crate::app::export::{export_directory_tree, export_search_results};
use crate::app::state::UiEvent;
use crate::core::models::{ExplorerItem, format_integer};

impl ExplorerController {
    /// Exporta os arquivos `files` de `items`, nessa ordem.
    pub fn export_search_results_async(
        &mut self,
        output_file: PathBuf,
        items: Arc<Vec<ExplorerItem>>,
        files: Vec<usize>,
        include_lines: bool,
    ) {
        self.state.status = t!("Exportando resultados…", "Exporting results…").to_string();
        self.background("gt-export-results", move |_| {
            let rows = files.iter().filter_map(|&i| items.get(i));
            match export_search_results(&output_file, rows, include_lines) {
                Ok(()) => UiEvent::SearchResultsExported {
                    status: tf!(
                        "Resultados exportados para {}",
                        "Results exported to {}",
                        output_file.display()
                    ),
                    error: None,
                },
                Err(err) => UiEvent::SearchResultsExported {
                    status: tf!("Falha ao exportar: {err}", "Export failed: {err}"),
                    error: Some(err.to_string()),
                },
            }
        });
    }

    pub fn export_directory_tree_async(&mut self, target_dir: PathBuf, output_file: PathBuf) {
        self.state.status = t!(
            "Exportando lista de pastas e subpastas…",
            "Exporting the list of folders and subfolders…"
        )
        .to_string();
        let show_hidden = self.state.show_hidden;
        self.background("gt-export-tree", move |_| {
            match export_directory_tree(&target_dir, &output_file, show_hidden) {
                Ok(stats) => UiEvent::DirectoryTreeExported {
                    status: tf!(
                        "Lista exportada: {} pastas · {} arquivos em {}",
                        "List exported: {} folders · {} files to {}",
                        format_integer(stats.folders),
                        format_integer(stats.files),
                        output_file.display()
                    ),
                    dialog_error: None,
                },
                Err(err) => UiEvent::DirectoryTreeExported {
                    status: t!(
                        "Falha ao exportar lista de pastas.",
                        "Failed to export the folder list."
                    )
                    .to_string(),
                    dialog_error: Some(err.to_string()),
                },
            }
        });
    }
}
