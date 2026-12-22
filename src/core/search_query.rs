mod dates;
use dates::DateFilter;
pub use dates::DateRange;
mod preview;

use crate::core::matcher::{FileSearchMatcher, NeedleMatcher, SinglePattern};
use crate::core::models::ContentSearchSummary;
use jiff::tz::TimeZone;
pub(crate) use preview::{
    BlockSearch, count_line_breaks, preview_line, preview_range, suffix_start,
};
use preview::{build_preview_for_lines, merge_spans};
use regex::{Regex, RegexBuilder};
use std::time::SystemTime;
use thiserror::Error;

pub const MAX_LITERAL_CHARACTERS: usize = 32_768;
pub const MAX_PREVIEW_LINES: usize = 200;
pub const MAX_PREVIEW_CHARACTERS: usize = 512;
pub(crate) const PREVIEW_CONTEXT: usize = 128;
pub const MAX_BOOLEAN_CHARACTERS: usize = 32_768;
const MAX_PAREN_DEPTH: usize = 64;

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

#[derive(Debug, Clone)]
enum ContentMatcher {
    Always,
    Literal(LiteralPattern),
    Boolean(BooleanExpr),
    Regex(Regex),
}

/// Validated, pre-compiled search query reusable across all worker threads without locking.
#[derive(Debug, Clone)]
pub struct CompiledSearchQuery {
    name: NameMatcher,
    content: ContentMatcher,
    /// Aho-Corasick fast path for OR-of-plain-substrings: `(automaton, case_sensitive)`.
    or_scan: Option<(aho_corasick::AhoCorasick, bool)>,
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

        let has_contents = !request.contents_query.trim().is_empty();
        let name = if request.name_query.trim().is_empty() {
            NameMatcher::Always
        } else {
            match request.name_mode {
                FileNameSearchMode::Wildcards => NameMatcher::Wildcards(
                    FileSearchMatcher::compile(Some(&request.name_query), request.match_case),
                ),
                FileNameSearchMode::Boolean => NameMatcher::Boolean(parse_boolean(
                    &request.name_query,
                    request.match_case,
                    true,
                )?),
                FileNameSearchMode::RegularExpression => NameMatcher::Regex(compile_regex(
                    &request.name_query,
                    request.match_case,
                    t!("nome", "name"),
                )?),
            }
        };

        let content = if !has_contents {
            ContentMatcher::Always
        } else {
            match request.contents_mode {
                ContentSearchMode::Literal => ContentMatcher::Literal(LiteralPattern::new(
                    &request.contents_query,
                    request.match_case,
                    request.whole_word,
                )?),
                ContentSearchMode::Boolean => ContentMatcher::Boolean(parse_boolean_with_word(
                    &request.contents_query,
                    request.match_case,
                    false,
                    request.whole_word,
                )?),
                ContentSearchMode::RegularExpression => ContentMatcher::Regex(compile_regex(
                    &request.contents_query,
                    request.match_case,
                    t!("conteúdo", "content"),
                )?),
            }
        };

        // ORs of plain substrings (case-sensitive or ASCII case-insensitive) can be evaluated in one pass.
        let or_scan = if let ContentMatcher::Boolean(BooleanExpr::Or(terms)) = &content
            && terms.len() >= 3
            && !request.whole_word
        {
            terms
                .iter()
                .map(|term| match term {
                    BooleanExpr::Term(TermMatcher::Substring(pattern))
                        if request.match_case || pattern.text.is_ascii() =>
                    {
                        Some(pattern.text.as_str())
                    }
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .and_then(|words| {
                    aho_corasick::AhoCorasickBuilder::new()
                        .ascii_case_insensitive(!request.match_case)
                        .build(words)
                        .ok()
                        .map(|ac| (ac, request.match_case))
                })
        } else {
            None
        };
        let zone = std::cell::LazyCell::new(TimeZone::system);
        Ok(Self {
            or_scan,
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

#[derive(Debug, Clone)]
struct LiteralPattern {
    text: String,
    matcher: NeedleMatcher,
    whole_word: bool,
}

impl LiteralPattern {
    fn new(text: &str, match_case: bool, whole_word: bool) -> Result<Self, SearchQueryError> {
        Ok(Self {
            text: text.to_owned(),
            matcher: NeedleMatcher::new(text, match_case)?,
            whole_word,
        })
    }

    fn is_match(&self, value: &str) -> bool {
        if self
            .matcher
            .find_first_bounded(value, 0, self.whole_word, false)
            .is_some()
        {
            return true;
        }
        self.fold_special_letters(value).is_some_and(|folded| {
            self.matcher
                .find_first_bounded(&folded, 0, false, false)
                .is_some()
        })
    }

    // A caixa Unicode da busca booleana também reconhece ı e ſ como I e S.
    // Não percorra o texto outra vez se o termo não puder conter essas letras.
    fn fold_special_letters(&self, value: &str) -> Option<String> {
        if self.whole_word
            || !matches!(self.matcher, NeedleMatcher::AsciiInsensitive { .. })
            || !self
                .text
                .bytes()
                .any(|b| matches!(b, b'i' | b'I' | b's' | b'S'))
            || value.is_ascii()
            || !value.contains(['ı', 'ſ'])
        {
            return None;
        }
        Some(
            value
                .chars()
                .map(|ch| match ch {
                    'ı' => 'i',
                    'ſ' => 's',
                    _ => ch,
                })
                .collect(),
        )
    }
}

#[derive(Debug, Clone)]
enum TermMatcher {
    Wildcard(SinglePattern),
    Substring(LiteralPattern),
}

impl TermMatcher {
    fn is_match(&self, value: &str) -> bool {
        match self {
            Self::Wildcard(p) => p.is_match(value),
            Self::Substring(pattern) => pattern.is_match(value),
        }
    }

    fn append_matches(&self, value: &str, spans: &mut Vec<(usize, usize)>) {
        if let Self::Substring(pattern) = self {
            let folded = pattern.fold_special_letters(value);
            let first = spans.len();
            pattern.matcher.append_matches(
                folded.as_deref().unwrap_or(value),
                pattern.whole_word,
                0,
                spans,
            );
            if folded.is_some() {
                // Cada ı ou ſ normalizado encurtou o texto em um byte. Restaure os
                // índices no original numa única passagem pelas ocorrências.
                let mut changes = value.match_indices(['ı', 'ſ']).peekable();
                let mut delta = 0;
                for (start, end) in &mut spans[first..] {
                    for offset in [start, end] {
                        while changes.next_if(|&(i, _)| i < *offset + delta).is_some() {
                            delta += 1;
                        }
                        *offset += delta;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
enum BooleanExpr {
    Term(TermMatcher),
    Not(Box<BooleanExpr>),
    And(Vec<BooleanExpr>),
    Or(Vec<BooleanExpr>),
}

impl BooleanExpr {
    fn is_match(&self, value: &str) -> bool {
        match self {
            BooleanExpr::Term(m) => m.is_match(value),
            BooleanExpr::Not(inner) => !inner.is_match(value),
            BooleanExpr::And(items) => items.iter().all(|e| e.is_match(value)),
            BooleanExpr::Or(items) => items.iter().any(|e| e.is_match(value)),
        }
    }

    /// Cada termo, com `positive` falso dentro de NOT, na ordem que `eval` consome.
    fn for_each_term<'a>(&'a self, positive: bool, f: &mut impl FnMut(&'a TermMatcher, bool)) {
        match self {
            BooleanExpr::Term(t) => f(t, positive),
            BooleanExpr::Not(inner) => inner.for_each_term(false, f),
            BooleanExpr::And(items) | BooleanExpr::Or(items) => {
                for it in items {
                    it.for_each_term(positive, f);
                }
            }
        }
    }

    /// Avalia pela presença de cada termo; percorre tudo para manter a ordem de `for_each_term`.
    fn eval(&self, seen: &mut std::slice::Iter<'_, bool>) -> bool {
        match self {
            BooleanExpr::Term(_) => seen.next() == Some(&true),
            BooleanExpr::Not(inner) => !inner.eval(seen),
            BooleanExpr::And(items) => items.iter().fold(true, |all, e| e.eval(seen) & all),
            BooleanExpr::Or(items) => items.iter().fold(false, |any, e| e.eval(seen) | any),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    Term,
    And,
    Or,
    Not,
    Open,
    Close,
    End,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    text: String,
    position: usize,
    quoted: bool,
}

struct BooleanParser {
    chars: Vec<char>,
    pos: usize,
    depth: usize,
    current: Token,
    match_case: bool,
    allow_wildcards: bool,
    whole_word: bool,
}

fn parse_boolean(
    query: &str,
    match_case: bool,
    allow_wildcards: bool,
) -> Result<BooleanExpr, SearchQueryError> {
    parse_boolean_with_word(query, match_case, allow_wildcards, false)
}

fn parse_boolean_with_word(
    query: &str,
    match_case: bool,
    allow_wildcards: bool,
    whole_word: bool,
) -> Result<BooleanExpr, SearchQueryError> {
    let chars: Vec<char> = query.chars().collect();
    if chars.len() > MAX_BOOLEAN_CHARACTERS {
        return Err(SearchQueryError(
            t!(
                "A pesquisa booleana é muito longa (máximo de 32768 caracteres).",
                "The boolean search is too long (maximum of 32768 characters)."
            )
            .to_string(),
        ));
    }
    let mut parser = BooleanParser {
        chars,
        pos: 0,
        depth: 0,
        current: Token {
            kind: TokenKind::End,
            text: String::new(),
            position: 0,
            quoted: false,
        },
        match_case,
        allow_wildcards,
        whole_word,
    };
    parser.current = parser.next_token()?;
    parser.parse()
}

impl BooleanParser {
    fn parse(&mut self) -> Result<BooleanExpr, SearchQueryError> {
        let expr = self.parse_or()?;
        if self.current.kind != TokenKind::End {
            return Err(self.error(t!(
                "Termo ou parêntese inesperado",
                "Unexpected term or parenthesis"
            )));
        }
        Ok(expr)
    }

    fn parse_or(&mut self) -> Result<BooleanExpr, SearchQueryError> {
        let mut operands = vec![self.parse_and()?];
        while self.current.kind == TokenKind::Or {
            self.advance()?;
            operands.push(self.parse_and()?);
        }
        if operands.len() == 1 {
            Ok(operands.pop().unwrap())
        } else {
            Ok(BooleanExpr::Or(operands))
        }
    }

    fn parse_and(&mut self) -> Result<BooleanExpr, SearchQueryError> {
        let mut operands = vec![self.parse_unary()?];
        while matches!(
            self.current.kind,
            TokenKind::And | TokenKind::Term | TokenKind::Not | TokenKind::Open
        ) {
            if self.current.kind == TokenKind::And {
                self.advance()?;
            }
            operands.push(self.parse_unary()?);
        }
        if operands.len() == 1 {
            Ok(operands.pop().unwrap())
        } else {
            Ok(BooleanExpr::And(operands))
        }
    }

    fn parse_unary(&mut self) -> Result<BooleanExpr, SearchQueryError> {
        let mut negate = false;
        while self.current.kind == TokenKind::Not {
            negate = !negate;
            self.advance()?;
        }
        let operand = match self.current.kind {
            TokenKind::Term => {
                let term = self.make_term(&self.current)?;
                self.advance()?;
                term
            }
            TokenKind::Open => {
                self.depth += 1;
                if self.depth > MAX_PAREN_DEPTH {
                    return Err(self.error(t!(
                        "Há parênteses aninhados demais (máximo de 64 níveis)",
                        "Too many nested parentheses (maximum of 64 levels)"
                    )));
                }
                self.advance()?;
                let inner = self.parse_or()?;
                if self.current.kind != TokenKind::Close {
                    return Err(self.error(t!(
                        "Falta fechar um parêntese",
                        "Missing closing parenthesis"
                    )));
                }
                self.advance()?;
                self.depth -= 1;
                inner
            }
            _ => {
                return Err(self.error(t!(
                    "Informe uma palavra, uma frase entre aspas ou uma expressão entre parênteses",
                    "Enter a word, a quoted phrase or an expression in parentheses"
                )));
            }
        };
        if negate {
            Ok(BooleanExpr::Not(Box::new(operand)))
        } else {
            Ok(operand)
        }
    }

    fn make_term(&self, token: &Token) -> Result<BooleanExpr, SearchQueryError> {
        let term = if self.allow_wildcards && !token.quoted {
            TermMatcher::Wildcard(SinglePattern::compile(&token.text, self.match_case))
        } else {
            TermMatcher::Substring(LiteralPattern::new(
                &token.text,
                self.match_case,
                self.whole_word,
            )?)
        };
        Ok(BooleanExpr::Term(term))
    }

    fn advance(&mut self) -> Result<(), SearchQueryError> {
        self.current = self.next_token()?;
        Ok(())
    }

    fn next_token(&mut self) -> Result<Token, SearchQueryError> {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
        let start = self.pos;
        if self.pos >= self.chars.len() {
            return Ok(Token {
                kind: TokenKind::End,
                text: String::new(),
                position: start,
                quoted: false,
            });
        }
        let ch = self.chars[self.pos];
        self.pos += 1;
        if ch == '(' {
            return Ok(Token {
                kind: TokenKind::Open,
                text: "(".to_string(),
                position: start,
                quoted: false,
            });
        }
        if ch == ')' {
            return Ok(Token {
                kind: TokenKind::Close,
                text: ")".to_string(),
                position: start,
                quoted: false,
            });
        }
        if ch == '"' {
            let mut phrase = String::new();
            while self.pos < self.chars.len() {
                let mut c = self.chars[self.pos];
                self.pos += 1;
                if c == '"' {
                    if phrase.is_empty() {
                        return Err(Self::error_at(
                            t!(
                                "A frase entre aspas está vazia",
                                "The quoted phrase is empty"
                            ),
                            start,
                        ));
                    }
                    return Ok(Token {
                        kind: TokenKind::Term,
                        text: phrase,
                        position: start,
                        quoted: true,
                    });
                }
                if c == '\\'
                    && self.pos < self.chars.len()
                    && (self.chars[self.pos] == '"' || self.chars[self.pos] == '\\')
                {
                    c = self.chars[self.pos];
                    self.pos += 1;
                }
                phrase.push(c);
            }
            return Err(Self::error_at(
                t!(
                    "Falta fechar as aspas da frase",
                    "Missing closing quote for the phrase"
                ),
                start,
            ));
        }

        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c.is_whitespace() || c == '(' || c == ')' || c == '"' {
                break;
            }
            self.pos += 1;
        }
        let term: String = self.chars[start..self.pos].iter().collect();
        // Só operadores em maiúsculas, como no manual: "not found" minúsculo é texto.
        let kind = match term.as_str() {
            "AND" => TokenKind::And,
            "OR" => TokenKind::Or,
            "NOT" => TokenKind::Not,
            _ => TokenKind::Term,
        };
        Ok(Token {
            kind,
            text: term,
            position: start,
            quoted: false,
        })
    }

    fn error(&self, message: &str) -> SearchQueryError {
        Self::error_at(message, self.current.position)
    }

    fn error_at(message: &str, position: usize) -> SearchQueryError {
        SearchQueryError(tf!(
            "Pesquisa booleana inválida na posição {}: {message}.",
            "Invalid boolean search at position {}: {message}.",
            position + 1
        ))
    }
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
