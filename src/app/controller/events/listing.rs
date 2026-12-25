//! Fim das listagens e das pesquisas.
use super::EventOutcome;
use crate::app::controller::ExplorerController;
use crate::app::search_service::{FileSearchProgress, FileSearchResult};
use crate::core::models::{ExplorerItem, SortColumn, format_elapsed_precise, format_integer};
use crate::core::search_results::ResultRows;

impl ExplorerController {
    pub(super) fn directory_loaded(
        &mut self,
        (visible, order, filter): (Vec<usize>, (SortColumn, bool), String),
        items: Vec<ExplorerItem>,
        status: String,
        out: &mut EventOutcome,
    ) {
        self.state.is_loading = false;
        self.state.is_searching = false;
        self.pending_nav = None;
        // Só descarte entradas antigas depois que a navegação puder ser confirmada.
        let history = &mut self.state.active_tab_mut().back_stack;
        if history.len() > 256 {
            history.drain(..64);
        }
        self.state.all_items = items.into();
        self.state.apply_visible(visible, order, Some(&filter));
        self.finish_load_timing();
        self.state.status = status;
        out.directory_loaded = true;
    }

    pub(super) fn directory_load_failed(&mut self, message: String, out: &mut EventOutcome) {
        self.state.is_loading = false;
        self.state.is_searching = false;
        self.finish_load_timing();
        self.state.all_items = Default::default();
        self.state.visible = Default::default();
        self.state.update_counts();
        self.state.status = message.clone();
        out.directory_loaded = true;
        out.load_failed = Some(message);
    }

    pub(super) fn search_finished(
        &mut self,
        (visible, order): (Vec<usize>, (SortColumn, bool)),
        items: Vec<ExplorerItem>,
        result_rows: ResultRows,
        result: FileSearchResult,
        literal: bool,
        out: &mut EventOutcome,
    ) {
        self.state.is_loading = false;
        self.state.is_searching = false;
        self.finish_load_timing();
        self.state.status = finished_status(&result, items.len(), literal);
        self.state.all_items = items.into();
        self.state.result_rows = result_rows;
        self.state.last_search_result = Some(result);
        self.state.apply_visible(visible, order, None);
        out.search_finished = true;
        out.directory_loaded = true;
    }

    fn finish_load_timing(&mut self) {
        self.state.last_load_elapsed = self.state.load_started.take().map(|t| t.elapsed());
    }
}

/// " · N linhas", só quando a pesquisa olha o conteúdo.
fn lines_part(matching_lines: u64, literal: bool) -> String {
    if !literal && matching_lines == 0 {
        return String::new();
    }
    tf!(
        " · {} linhas",
        " · {} lines",
        format_integer(matching_lines)
    )
}

pub(super) fn progress_status(progress: &FileSearchProgress, literal: bool) -> String {
    let lines_part = lines_part(progress.matching_lines, literal);
    tf!(
        "Pesquisando… {} examinados · {} encontrados{lines_part} · {}",
        "Searching… {} examined · {} found{lines_part} · {}",
        format_integer(progress.examined_files),
        format_integer(progress.found_files as u64),
        format_elapsed_precise(progress.elapsed)
    )
}

fn finished_status(result: &FileSearchResult, found: usize, literal: bool) -> String {
    let lines_part = lines_part(result.matching_lines, literal);
    let headline = if result.truncated {
        t!(
            "Limite de resultados atingido (parcial)",
            "Result limit reached (partial)"
        )
    } else if result.cancelled {
        t!("Busca cancelada (parcial)", "Search canceled (partial)")
    } else {
        t!("Busca concluída", "Search completed")
    };
    let mut status = tf!(
        "{headline}: {} encontrados em {} examinados{lines_part} · Tempo: {}",
        "{headline}: {} found in {} examined{lines_part} · Time: {}",
        format_integer(found as u64),
        format_integer(result.examined_files),
        format_elapsed_precise(result.elapsed)
    );
    if result.errors > 0 {
        status.push_str(&tf!(" · {} erros", " · {} errors", result.errors));
    }
    status
}
