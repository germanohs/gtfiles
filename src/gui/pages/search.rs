//! Página da pesquisa avançada: critérios de um lado e resultados do outro.
mod form;
mod results;
mod sort;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use jiff::civil::Date;
use kit_rune::prelude::*;
use kit_rune::rune::PointerPress;
use kit_rune::rune_kit::{DateFieldState, SelectState};
use kit_rune::shell::Page;

use crate::core::search_query::{
    CompiledSearchQuery, ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode,
    SearchRequest,
};
use crate::core::search_results::ResultRows;
use crate::gui::app::GtApp;
use crate::gui::sorting::Sorting;

/// Largura da página a partir da qual os critérios ficam ao lado dos resultados.
const SIDE_BY_SIDE_W: f32 = 860.0;
const CRITERIA_W: f32 = 360.0;
const GAP: f32 = 16.0;
/// Altura mínima dos resultados quando ficam abaixo dos critérios e a página rola.
const RESULTS_MIN_H: f32 = 440.0;

/// O campo que precisa ser corrigido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Criterion {
    Name,
    Contents,
    /// Índice em [`SearchForm::dates`].
    Date(usize),
}

/// Os campos da pesquisa avançada e o que está marcado nos resultados.
pub struct SearchForm {
    name: TextEdit,
    name_mode: FileNameSearchMode,
    contents: TextEdit,
    contents_mode: ContentSearchMode,
    encoding: ContentEncoding,
    workers: usize,
    match_case: bool,
    whole_word: bool,
    subfolders: bool,
    hidden: bool,
    documents: bool,
    use_index: bool,
    /// Modificado, criado e acessado: o começo e o fim de cada período, como digitados.
    dates: [TextEdit; 6],
    /// O calendário de cada campo de `dates`.
    calendars: [DateFieldState; 6],
    /// A parte de datas e threads está aberta.
    more: bool,
    /// Listas abertas: modo do nome, modo do conteúdo e codificação.
    selects: [SelectState; 3],
    error: Option<(Criterion, String)>,
    /// Arquivo marcado nos resultados: a pesquisa (`load_version`) e a linha dele.
    current: Option<(u64, usize)>,
    /// Deslocamento vertical e altura à vista da lista de resultados.
    viewport: (f32, f32),
    sorting: Option<Sorting<ResultRows>>,
    /// Arquivo com o menu do botão direito aberto.
    menu: Option<(PathBuf, PointerPress)>,
}

impl Default for SearchForm {
    fn default() -> Self {
        Self {
            name: TextEdit::default(),
            name_mode: FileNameSearchMode::Wildcards,
            contents: TextEdit::default(),
            contents_mode: ContentSearchMode::Literal,
            encoding: ContentEncoding::AutoUtf8OrLatin1,
            workers: SearchRequest::default().content_workers,
            match_case: false,
            whole_word: false,
            subfolders: true,
            hidden: false,
            documents: false,
            use_index: false,
            dates: Default::default(),
            calendars: Default::default(),
            more: false,
            selects: Default::default(),
            error: None,
            current: None,
            viewport: (0.0, 0.0),
            sorting: None,
            menu: None,
        }
    }
}

/// A data digitada, `None` se o campo está vazio. Pela metade ou fora do calendário é erro.
pub(super) fn date_of(field: &TextEdit) -> Result<Option<Date>, String> {
    let typed = field.text.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    Date::strptime("%d/%m/%Y", typed)
        .or_else(|_| Date::strptime("%Y-%m-%d", typed))
        .ok()
        // "25" no lugar de "2025" seria o ano 25.
        .filter(|date| date.year() >= 1000)
        .map(Some)
        .ok_or_else(|| {
            t!(
                "Data inválida. Use dd/mm/aaaa (ex.: 31/12/2025).",
                "Invalid date. Use dd/mm/yyyy (e.g. 31/12/2025)."
            )
            .into()
        })
}

impl SearchForm {
    /// O período que começa em `dates[first]`.
    fn range(&self, first: usize, label: &str) -> Result<DateRange, (Criterion, String)> {
        let at = |i: usize| date_of(&self.dates[i]).map_err(|e| (Criterion::Date(i), e));
        DateRange::new(at(first)?, at(first + 1)?)
            .validate(label)
            .map_err(|e| (Criterion::Date(first), e.0))
    }

    fn to_request(&self) -> Result<SearchRequest, (Criterion, String)> {
        let request = SearchRequest {
            name_query: self.name.text.to_string(),
            name_mode: self.name_mode,
            contents_query: self.contents.text.to_string(),
            contents_mode: self.contents_mode,
            content_encoding: self.encoding,
            content_workers: self.workers,
            match_case: self.match_case,
            whole_word: self.whole_word,
            search_subfolders: self.subfolders,
            show_hidden: self.hidden,
            search_documents: self.documents,
            use_index: self.use_index,
            modified: self.range(0, t!("modificação", "modified"))?,
            created: self.range(2, t!("criação", "created"))?,
            last_accessed: self.range(4, t!("acesso", "accessed"))?,
        };
        if !request.has_criteria() {
            let message = t!(
                "Informe um nome, um conteúdo ou uma data.",
                "Enter a name, a content or a date."
            );
            return Err((Criterion::Name, message.into()));
        }
        Ok(request)
    }
}

impl GtApp {
    pub(in crate::gui) fn search_page(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> Page {
        let folder = &self.ctrl.state.active_tab().current_path;
        let page = Page::new(t!("Pesquisa avançada", "Advanced search")).subtitle(tf!(
            "Em {}",
            "In {}",
            folder.display()
        ));
        let side_by_side = width >= SIDE_BY_SIDE_W;
        let criteria = self.search_criteria(k, side_by_side, layer);
        // O que sobra para os resultados, sem a borda do cartão deles.
        let beside = if side_by_side { CRITERIA_W + GAP } else { 0.0 };
        let results_w = width - beside - 2.0;
        let results = self
            .search_results(k, results_w, layer)
            .grow(1.0)
            .min_w(0.0);
        if side_by_side {
            page.fixed().child(
                row()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .gap(GAP)
                    .child(criteria.w(CRITERIA_W).h_full())
                    .child(results.h_full()),
            )
        } else {
            page.child(criteria.w_full())
                .child(results.w_full().min_h(RESULTS_MIN_H))
        }
    }

    /// Pesquisa com os critérios da tela ou mostra qual deles corrigir.
    fn start_search(&mut self, tx: &mut Tx) {
        let started = self.adv_search.to_request().and_then(|request| {
            let name_only = SearchRequest {
                contents_query: String::new(),
                ..request.clone()
            };
            self.ctrl.start_advanced_search(request).map_err(|message| {
                // A mensagem não diz de qual texto veio: o nome sozinho também falha?
                match CompiledSearchQuery::compile(&name_only) {
                    Ok(_) => (Criterion::Contents, message),
                    Err(_) => (Criterion::Name, message),
                }
            })
        });
        match started {
            Ok(()) => {
                self.adv_search.error = None;
                self.search_debounce = None;
                let text = self.ctrl.state.active_tab().search_text.clone();
                self.search.replace_text(&text);
                self.clear_selection();
                // Na janela estreita os resultados ficam abaixo dos critérios.
                tx.scroll_into_view("results");
            }
            Err((at, message)) => {
                let field = match at {
                    Criterion::Name => "search-name",
                    Criterion::Contents => "search-contents",
                    Criterion::Date(i) => {
                        self.adv_search.more = true;
                        form::DATE_KEYS[i]
                    }
                };
                tx.focus_when_shown(field, true);
                tx.scroll_into_view("search-error");
                self.adv_search.error = Some((at, message));
            }
        }
    }
}
