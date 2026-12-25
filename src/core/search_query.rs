//! A consulta da pesquisa: o que o usuário pediu (`SearchRequest`) e a forma compilada, que os
//! leitores compartilham sem trava.
mod boolean;
mod dates;
mod preview;
mod term;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder};
use jiff::tz::TimeZone;
use regex::{Regex, RegexBuilder};
use std::cell::LazyCell;
use std::time::SystemTime;
use thiserror::Error;

use self::boolean::{BooleanExpr, parse_boolean};
use self::dates::DateFilter;
pub use self::dates::DateRange;
pub(crate) use self::preview::{
    BlockSearch, count_line_breaks, preview_line, preview_range, suffix_start,
};
use self::preview::{build_preview_for_lines, merge_spans};
use self::term::{LiteralPattern, TermMatcher};
use crate::core::matcher::{FileSearchMatcher, NeedleMatcher};
use crate::core::models::ContentSearchSummary;

pub const MAX_LITERAL_CHARACTERS: usize = 32_768;
pub const MAX_PREVIEW_LINES: usize = 200;
pub const MAX_PREVIEW_CHARACTERS: usize = 512;
pub(crate) const PREVIEW_CONTEXT: usize = 128;
pub const MAX_BOOLEAN_CHARACTERS: usize = 32_768;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("{0}")]
pub struct SearchQueryError(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileNameSearchMode {
    Wildcards = 0,
    Boolean = 1,
    RegularExpression = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentSearchMode {
    Boolean = 0,
    RegularExpression = 1,
    Literal = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentEncoding {
    Automatic = 0,
    Utf8 = 1,
    Windows1252 = 2,
    AutoUtf8OrLatin1 = 3,
    Iso88591 = 4,
    Ibm850 = 5,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub name_query: String,
    pub name_mode: FileNameSearchMode,
    pub contents_query: String,
    pub contents_mode: ContentSearchMode,
    pub content_encoding: ContentEncoding,
    pub content_workers: usize,
    /// Opt-in local cache for repeated literal searches.
    pub use_index: bool,
    pub match_case: bool,
    pub whole_word: bool,
    pub search_subfolders: bool,
    pub show_hidden: bool,
    pub search_documents: bool,
    pub modified: DateRange,
    pub created: DateRange,
    pub last_accessed: DateRange,
}

impl Default for SearchRequest {
    fn default() -> Self {
        let cpus = crate::core::parallel::available_threads()
            .clamp(1, crate::core::parallel::MAX_PARALLEL);
        Self {
            name_query: String::new(),
            name_mode: FileNameSearchMode::Wildcards,
            contents_query: String::new(),
            contents_mode: ContentSearchMode::Literal,
            content_encoding: ContentEncoding::Automatic,
            content_workers: cpus,
            use_index: false,
            match_case: false,
            whole_word: false,
            search_subfolders: false,
            show_hidden: false,
            search_documents: false,
            modified: DateRange::default(),
            created: DateRange::default(),
            last_accessed: DateRange::default(),
        }
    }
}

impl SearchRequest {
    pub fn has_criteria(&self) -> bool {
        !self.name_query.trim().is_empty()
            || !self.contents_query.trim().is_empty()
            || self.modified.has_criteria()
            || self.created.has_criteria()
            || self.last_accessed.has_criteria()
    }
}

#[derive(Debug, Clone)]
enum NameMatcher {
    Always,
    Wildcards(FileSearchMatcher),
    Boolean(BooleanExpr),
    Regex(Regex),
}

impl NameMatcher {
    fn compile(request: &SearchRequest) -> Result<Self, SearchQueryError> {
        let query = &request.name_query;
        if query.trim().is_empty() {
            return Ok(Self::Always);
        }
        let case = request.match_case;
        Ok(match request.name_mode {
            FileNameSearchMode::Wildcards => {
                Self::Wildcards(FileSearchMatcher::compile(Some(query), case))
            }
            FileNameSearchMode::Boolean => Self::Boolean(parse_boolean(query, case, true, false)?),
            FileNameSearchMode::RegularExpression => {
                Self::Regex(compile_regex(query, case, t!("nome", "name"))?)
            }
        })
    }
}

#[derive(Debug, Clone)]
enum ContentMatcher {
    Always,
    Literal(LiteralPattern),
    Boolean(BooleanExpr),
    Regex(Regex),
}

impl ContentMatcher {
    fn compile(request: &SearchRequest) -> Result<Self, SearchQueryError> {
        let query = &request.contents_query;
        if query.trim().is_empty() {
            return Ok(Self::Always);
        }
        let (case, word) = (request.match_case, request.whole_word);
        Ok(match request.contents_mode {
            ContentSearchMode::Literal => Self::Literal(LiteralPattern::new(query, case, word)?),
            ContentSearchMode::Boolean => Self::Boolean(parse_boolean(query, case, false, word)?),
            ContentSearchMode::RegularExpression => {
                Self::Regex(compile_regex(query, case, t!("conteúdo", "content"))?)
            }
        })
    }

    /// ORs of plain substrings (case-sensitive or ASCII case-insensitive) can be evaluated in one pass.
    fn or_scan(&self, request: &SearchRequest) -> Option<(AhoCorasick, bool)> {
        let Self::Boolean(BooleanExpr::Or(terms)) = self else {
            return None;
        };
        if terms.len() < 3 || request.whole_word {
            return None;
        }
        let words = terms
            .iter()
            .map(|term| match term {
                BooleanExpr::Term(TermMatcher::Substring(pattern))
                    if request.match_case || pattern.text.is_ascii() =>
                {
                    Some(pattern.text.as_str())
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        AhoCorasickBuilder::new()
            .ascii_case_insensitive(!request.match_case)
            .build(words)
            .ok()
            .map(|scan| (scan, request.match_case))
    }
}

/// Validated, pre-compiled search query reusable across all worker threads without locking.
#[derive(Debug, Clone)]
pub struct CompiledSearchQuery {
    name: NameMatcher,
    content: ContentMatcher,
    /// Aho-Corasick fast path for OR-of-plain-substrings: `(automaton, case_sensitive)`.
    or_scan: Option<(AhoCorasick, bool)>,
    modified: DateFilter,
    created: DateFilter,
    last_accessed: DateFilter,
    whole_word: bool,
}

impl CompiledSearchQuery {
    pub fn compile(request: &SearchRequest) -> Result<Self, SearchQueryError> {
        if !(1..=crate::core::parallel::MAX_PARALLEL).contains(&request.content_workers) {
            return Err(SearchQueryError(tf!(
                "A quantidade de leitores de conteúdo deve estar entre 1 e {}.",
                "The number of content readers must be between 1 and {}.",
                crate::core::parallel::MAX_PARALLEL
            )));
        }

        let modified = request.modified.validate(t!("modificação", "modified"))?;
        let created = request.created.validate(t!("criação", "created"))?;
        let last_accessed = request
            .last_accessed
            .validate(t!("último acesso", "last accessed"))?;

        if request.contents_mode == ContentSearchMode::Literal {
            validate_literal(&request.contents_query)?;
        }

        let name = NameMatcher::compile(request)?;
        let content = ContentMatcher::compile(request)?;
        let zone = LazyCell::new(TimeZone::system);
        Ok(Self {
            or_scan: content.or_scan(request),
            name,
            content,
            modified: DateFilter::compile(modified, &zone),
            created: DateFilter::compile(created, &zone),
            last_accessed: DateFilter::compile(last_accessed, &zone),
            whole_word: request.whole_word,
        })
    }

    pub fn has_contents(&self) -> bool {
        !matches!(self.content, ContentMatcher::Always)
    }

    pub fn is_literal_content(&self) -> bool {
        matches!(self.content, ContentMatcher::Literal(_))
    }

    pub fn literal_content(&self) -> &str {
        match &self.content {
            ContentMatcher::Literal(pattern) => &pattern.text,
            _ => "",
        }
    }

    pub(crate) fn literal_matcher(&self) -> Option<&NeedleMatcher> {
        match &self.content {
            ContentMatcher::Literal(pattern) => Some(&pattern.matcher),
            _ => None,
        }
    }

    pub fn whole_word(&self) -> bool {
        self.whole_word
    }

    pub fn matches_name(&self, name: &str) -> bool {
        match &self.name {
            NameMatcher::Always => true,
            NameMatcher::Wildcards(m) => m.matches(name),
            NameMatcher::Boolean(expr) => expr.is_match(name),
            NameMatcher::Regex(re) => re.is_match(name),
        }
    }

    pub fn matches_content(&self, content: &str) -> bool {
        match &self.content {
            ContentMatcher::Always => true,
            ContentMatcher::Literal(pattern) => pattern.is_match(content),
            ContentMatcher::Boolean(expr) => {
                if let Some((scan, case_sensitive)) = &self.or_scan {
                    if scan.is_match(content) {
                        return true;
                    }
                    if *case_sensitive || content.is_ascii() {
                        return false;
                    }
                }
                expr.is_match(content)
            }
            ContentMatcher::Regex(re) => re.is_match(content),
        }
    }

    /// A expressão vale para o conteúdo completo, inclusive quando atravessa linhas.
    pub(crate) fn preview_if_matched(&self, text: &str) -> Option<ContentSearchSummary> {
        self.preview_if_matched_with_limit(text, MAX_PREVIEW_LINES)
    }

    pub(crate) fn preview_if_matched_with_limit(
        &self,
        text: &str,
        max_lines: usize,
    ) -> Option<ContentSearchSummary> {
        if self.matches_content(text) {
            self.extract_preview(text, max_lines)
        } else {
            None
        }
    }

    /// Extrai linhas correspondentes e intervalos de destaque para buscas Boolean/Regex
    /// (complementando o streaming linha-a-linha do modo Literal).
    pub fn extract_content_preview(&self, content: &str) -> Option<ContentSearchSummary> {
        self.extract_preview(content, MAX_PREVIEW_LINES)
    }

    fn extract_preview(&self, content: &str, max_lines: usize) -> Option<ContentSearchSummary> {
        match &self.content {
            ContentMatcher::Always | ContentMatcher::Literal(_) => None,
            ContentMatcher::Regex(re) => Some(build_preview_for_lines(
                content,
                max_lines,
                |line, need_spans| {
                    if !need_spans {
                        return (re.is_match(line), Vec::new());
                    }
                    let spans: Vec<(usize, usize)> =
                        re.find_iter(line).map(|m| (m.start(), m.end())).collect();
                    (!spans.is_empty(), spans)
                },
            )),
            ContentMatcher::Boolean(expr) => {
                let mut positive_terms = Vec::new();
                expr.for_each_term(true, &mut |term, positive| {
                    if positive {
                        positive_terms.push(term);
                    }
                });
                Some(build_preview_for_lines(
                    content,
                    max_lines,
                    |line, need_spans| {
                        if !need_spans {
                            let any = if positive_terms.is_empty() {
                                expr.is_match(line)
                            } else {
                                positive_terms.iter().any(|t| t.is_match(line))
                            };
                            return (any, Vec::new());
                        }
                        let mut spans = Vec::new();
                        for term in &positive_terms {
                            term.append_matches(line, &mut spans);
                        }
                        let any =
                            !spans.is_empty() || (positive_terms.is_empty() && expr.is_match(line));
                        (any, merge_spans(spans))
                    },
                ))
            }
        }
    }

    pub fn matches_dates(
        &self,
        modified: Option<SystemTime>,
        created: Option<SystemTime>,
        last_accessed: Option<SystemTime>,
    ) -> bool {
        self.modified.matches_system_time(modified)
            && self.created.matches_system_time(created)
            && self.last_accessed.matches_system_time(last_accessed)
    }
}

pub(crate) fn validate_literal(text: &str) -> Result<(), SearchQueryError> {
    if text.chars().count() > MAX_LITERAL_CHARACTERS {
        return Err(SearchQueryError(
            t!(
                "O texto da pesquisa literal é muito longo (máximo de 32768 caracteres).",
                "The literal search text is too long (maximum of 32768 characters)."
            )
            .to_string(),
        ));
    }
    if text.contains('\r') || text.contains('\n') {
        return Err(SearchQueryError(
            t!("A pesquisa literal deve conter apenas uma linha. Use uma expressão regular para pesquisar quebras de linha.", "The literal search must contain a single line only. Use a regular expression to search for line breaks.")
                .to_string(),
        ));
    }
    Ok(())
}

fn compile_regex(pattern: &str, match_case: bool, field: &str) -> Result<Regex, SearchQueryError> {
    // Rust's regex crate guarantees O(n) linear-time matching — immune to ReDoS/catastrophic backtracking.
    // `^` e `$` valem por linha, como na prévia (linha a linha) e no grep; `crlf` cobre arquivos do
    // Windows. Nome com quebra de linha é raro; nele `^` e `$` também valem por linha.
    RegexBuilder::new(pattern)
        .case_insensitive(!match_case)
        .multi_line(true)
        .crlf(true)
        .size_limit(32 * 1024 * 1024)
        .build()
        .map_err(|err| {
            SearchQueryError(tf!(
                "A expressão regular de {field} é inválida: {err}",
                "The {field} regular expression is invalid: {err}"
            ))
        })
}

pub(crate) fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub fn has_word_boundaries(text: &str, start: usize, end: usize) -> bool {
    if let Some(prev) = text[..start].chars().next_back()
        && is_word_char(prev)
    {
        return false;
    }
    if let Some(next) = text[end..].chars().next()
        && is_word_char(next)
    {
        return false;
    }
    true
}
