//! Pesquisa avançada, critérios e lista virtualizada dos resultados.
mod form;
mod results;

use eframe::egui;

use crate::core::search_query::{
    ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode, SearchRequest,
};
use crate::fluent::*;
use crate::gui::app::GtApp;

pub struct AdvancedSearchForm {
    pub name: String,
    pub name_mode: FileNameSearchMode,
    pub contents: String,
    pub contents_mode: ContentSearchMode,
    pub encoding: ContentEncoding,
    pub workers: usize,
    pub match_case: bool,
    pub whole_word: bool,
    pub subfolders: bool,
    pub hidden: bool,
    pub documents: bool,
    pub use_index: bool,
    pub dates: [String; 6],
    pub error: Option<String>,
}

impl Default for AdvancedSearchForm {
    fn default() -> Self {
        let d = SearchRequest::default();
        Self {
            name: String::new(),
            name_mode: FileNameSearchMode::Wildcards,
            contents: String::new(),
            contents_mode: ContentSearchMode::Literal,
            encoding: ContentEncoding::AutoUtf8OrLatin1,
            workers: d.content_workers,
            match_case: false,
            whole_word: false,
            subfolders: true,
            hidden: false,
            documents: false,
            use_index: false,
            dates: Default::default(),
            error: None,
        }
    }
}

fn parse_date(raw: &str, label: &str) -> Result<Option<jiff::civil::Date>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    jiff::civil::Date::strptime("%d/%m/%Y", raw)
        .or_else(|_| jiff::civil::Date::strptime("%Y-%m-%d", raw))
        .map(Some)
        .map_err(|_| {
            tf!(
                "Data {label} inválida: \"{raw}\". Use dd/mm/aaaa (ex.: 31/12/2025).",
                "Invalid {label} date: \"{raw}\". Use dd/mm/yyyy (e.g. 31/12/2025)."
            )
        })
}

impl AdvancedSearchForm {
    pub(crate) fn to_request(&self) -> Result<SearchRequest, String> {
        let range = |a: usize, la: &str, lb: &str| -> Result<DateRange, String> {
            Ok(DateRange::new(
                parse_date(&self.dates[a], la)?,
                parse_date(&self.dates[a + 1], lb)?,
            ))
        };
        let modified = range(
            0,
            t!("de modificação (de)", "modified (from)"),
            t!("de modificação (até)", "modified (to)"),
        )?;
        let created = range(
            2,
            t!("de criação (de)", "created (from)"),
            t!("de criação (até)", "created (to)"),
        )?;
        let accessed = range(
            4,
            t!("de acesso (de)", "accessed (from)"),
            t!("de acesso (até)", "accessed (to)"),
        )?;
        Ok(SearchRequest {
            name_query: self.name.clone(),
            name_mode: self.name_mode,
            contents_query: self.contents.clone(),
            contents_mode: self.contents_mode,
            content_encoding: self.encoding,
            content_workers: self.workers,
            match_case: self.match_case,
            whole_word: self.whole_word,
            search_subfolders: self.subfolders,
            show_hidden: self.hidden,
            search_documents: self.documents,
            use_index: self.use_index,
            modified: modified
                .validate(t!("de modificação", "modified"))
                .map_err(|e| e.0)?,
            created: created
                .validate(t!("de criação", "created"))
                .map_err(|e| e.0)?,
            last_accessed: accessed
                .validate(t!("de acesso", "accessed"))
                .map_err(|e| e.0)?,
        })
    }
}

impl GtApp {
    pub fn search_page(&mut self, ui: &mut egui::Ui) {
        page_fixed(ui, t!("Pesquisa", "Search"), |ui| {
            let field = self.field_with_enter(ui);
            let cur = self.ctrl.state.active_tab().current_path.clone();
            ui.label(caption(tf!("Em {}", "In {}", cur.display())));
            ui.add_space(SP_S);
            let request = card(ui, |ui| self.adv_search.show(ui, field));
            if let Some(e) = self.adv_search.error.clone()
                && info_bar(
                    ui,
                    Severity::Error,
                    t!("Pesquisa inválida", "Invalid search"),
                    &e,
                    true,
                )
            {
                self.adv_search.error = None;
            }
            if let Some(req) = request {
                self.adv_search.error = None;
                match self.ctrl.start_advanced_search(req) {
                    Ok(()) => {
                        self.search_input = self.ctrl.state.active_tab().search_text.clone();
                        self.clear_selection();
                    }
                    Err(e) => self.adv_search.error = Some(e),
                }
            }
            ui.add_space(SP_M);
            self.search_results(ui);
        });
    }

    /// O campo de texto em que Enter foi pressionado neste quadro.
    fn field_with_enter(&self, ui: &egui::Ui) -> Option<egui::Response> {
        // O TextEdit devolve o foco ao processar Enter. Capture antes e
        // limite o atalho aos critérios, evitando os botões e os resultados.
        let enter = self.modal.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Enter,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
            });
        if !enter {
            return None;
        }
        ui.memory(|m| m.focused())
            .and_then(|id| ui.ctx().read_response(id))
    }
}
