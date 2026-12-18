use crate::core::matcher::{
    FileSearchMatcher, NeedleMatcher, SinglePattern, contains_case_insensitive,
};
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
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

/// Optional inclusive local calendar day bounds (`De` ..= `Até`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DateRange {
    pub after: Option<Date>,
    pub before: Option<Date>,
}

impl DateRange {
    pub fn new(after: Option<Date>, before: Option<Date>) -> Self {
        Self { after, before }
    }

    pub fn has_criteria(&self) -> bool {
        self.after.is_some() || self.before.is_some()
    }

    pub fn validate(&self, label: &str) -> Result<Self, SearchQueryError> {
        if let (Some(a), Some(b)) = (self.after, self.before)
            && a > b
        {
            return Err(SearchQueryError(tf!(
                "O período de {label} é inválido: Depois de deve ser anterior ou igual a Antes de.",
                "The {label} date range is invalid: the start date must be earlier than or equal to the end date."
            )));
        }
        Ok(*self)
    }

    pub fn matches_date(&self, day: Date) -> bool {
        if let Some(a) = self.after
            && day < a
        {
            return false;
        }
        if let Some(b) = self.before
            && day > b
        {
            return false;
        }
        true
    }

    pub fn matches_local(&self, dt: Option<Timestamp>) -> bool {
        if !self.has_criteria() {
            return true;
        }
        match dt {
            Some(ts) => self.matches_date(TimeZone::system().to_datetime(ts).date()),
            None => false,
        }
    }

    pub fn matches_system_time(&self, st: Option<SystemTime>) -> bool {
        if !self.has_criteria() {
            return true;
        }
        match st.and_then(|t| Timestamp::try_from(t).ok()) {
            Some(ts) => self.matches_date(TimeZone::system().to_datetime(ts).date()),
            None => false,
        }
    }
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
    or_scan: Option<aho_corasick::AhoCorasick>,
    modified: DateRange,
    created: DateRange,
    last_accessed: DateRange,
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

        // Case-sensitive ORs of plain substrings can be evaluated in one pass.
        let or_scan = if let ContentMatcher::Boolean(BooleanExpr::Or(terms)) = &content
            && terms.len() >= 3
            && request.match_case
            && !request.whole_word
        {
            terms
                .iter()
                .map(|term| match term {
                    BooleanExpr::Term(TermMatcher::Substring(pattern)) => {
                        Some(pattern.text.as_str())
                    }
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .and_then(|words| aho_corasick::AhoCorasick::new(words).ok())
        } else {
            None
        };
        Ok(Self {
            or_scan,
            name,
            content,
            modified,
            created,
            last_accessed,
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
            ContentMatcher::Boolean(expr) => self
                .or_scan
                .as_ref()
                .map_or_else(|| expr.is_match(content), |scan| scan.is_match(content)),
            ContentMatcher::Regex(re) => re.is_match(content),
        }
    }

    /// A expressão vale para o conteúdo completo, inclusive quando atravessa linhas.
    pub(crate) fn preview_if_matched(&self, text: &str) -> Option<ContentSearchSummary> {
        if self.matches_content(text) {
            self.extract_content_preview(text)
        } else {
            None
        }
    }

    /// Extrai linhas correspondentes e intervalos de destaque para buscas Boolean/Regex
    /// (complementando o streaming linha-a-linha do modo Literal).
    pub fn extract_content_preview(&self, content: &str) -> Option<ContentSearchSummary> {
        match &self.content {
            ContentMatcher::Always | ContentMatcher::Literal(_) => None,
            ContentMatcher::Regex(re) => Some(build_preview_for_lines(
                content,
                MAX_PREVIEW_LINES,
                MAX_PREVIEW_CHARACTERS,
                |line| {
                    let spans: Vec<(usize, usize)> =
                        re.find_iter(line).map(|m| (m.start(), m.end())).collect();
                    (!spans.is_empty(), spans)
                },
            )),
            ContentMatcher::Boolean(expr) => {
                let mut positive_terms = Vec::new();
                expr.collect_positive_terms(&mut positive_terms);
                Some(build_preview_for_lines(
                    content,
                    MAX_PREVIEW_LINES,
                    MAX_PREVIEW_CHARACTERS,
                    |line| {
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

    pub fn matches_local_dates(
        &self,
        modified: Option<Timestamp>,
        created: Option<Timestamp>,
        last_accessed: Option<Timestamp>,
    ) -> bool {
        self.modified.matches_local(modified)
            && self.created.matches_local(created)
            && self.last_accessed.matches_local(last_accessed)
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
    RegexBuilder::new(pattern)
        .case_insensitive(!match_case)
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
            .find_first_bounded(value, self.whole_word, false)
            .is_some()
        {
            return true;
        }
        // Compatibilidade com a caixa Unicode da busca booleana em texto já decodificado.
        !self.whole_word
            && matches!(self.matcher, NeedleMatcher::AsciiInsensitive { .. })
            && value.contains(['ı', 'ſ'])
            && contains_case_insensitive(value, &self.text.to_ascii_uppercase())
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
            pattern
                .matcher
                .append_matches(value, pattern.whole_word, 0, spans);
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

    fn collect_positive_terms<'a>(&'a self, out: &mut Vec<&'a TermMatcher>) {
        match self {
            BooleanExpr::Term(t) => out.push(t),
            BooleanExpr::Not(_) => {}
            BooleanExpr::And(items) | BooleanExpr::Or(items) => {
                for it in items {
                    it.collect_positive_terms(out);
                }
            }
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
        let kind = match term.to_ascii_uppercase().as_str() {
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

fn merge_spans(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    spans.retain(|&(s, e)| s < e);
    if spans.len() < 2 {
        return spans;
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
            continue;
        }
        merged.push((s, e));
    }
    merged
}

fn build_preview_for_lines<F>(
    content: &str,
    max_lines: usize,
    max_chars: usize,
    mut eval_line: F,
) -> ContentSearchSummary
where
    F: FnMut(&str) -> (bool, Vec<(usize, usize)>),
{
    let mut matching_lines = 0u64;
    let mut lines = Vec::new();
    let mut preview_truncated = false;
    let bytes = content.as_bytes();
    let mut pos = 0usize;
    let mut line_number = 1u64;

    while pos < bytes.len() {
        let (line_end, next_pos) = match memchr::memchr2(b'\r', b'\n', &bytes[pos..]) {
            Some(rel) => {
                let end = pos + rel;
                let mut np = end + 1;
                if bytes[end] == b'\r' && bytes.get(np) == Some(&b'\n') {
                    np += 1;
                }
                (end, np)
            }
            None => (bytes.len(), bytes.len()),
        };

        let line = &content[pos..line_end];
        let (matched, spans) = eval_line(line);
        if matched {
            matching_lines += 1;
            if lines.len() < max_lines {
                let (snippet, clipped, shifted_spans) =
                    truncate_line_around_span(line, spans.first().copied(), &spans, max_chars);
                preview_truncated |= clipped;
                lines.push(ContentMatchLine {
                    line_number,
                    text: snippet,
                    matches: shifted_spans,
                });
            } else {
                preview_truncated = true;
            }
        }
        line_number += 1;
        pos = next_pos;
    }

    ContentSearchSummary {
        matching_lines,
        lines,
        preview_truncated,
    }
}

fn truncate_line_around_span(
    line: &str,
    anchor: Option<(usize, usize)>,
    spans: &[(usize, usize)],
    max_chars: usize,
) -> (String, bool, Vec<(usize, usize)>) {
    let total_chars = line.chars().count();
    if total_chars <= max_chars {
        return (line.to_string(), false, spans.to_vec());
    }
    let anchor_byte = anchor.map_or(0, |(s, _)| s.min(line.len()));
    let anchor_char = line[..anchor_byte].chars().count();
    let start_char = anchor_char.saturating_sub(PREVIEW_CONTEXT);
    let has_lead = start_char > 0;
    let body_cap = max_chars.saturating_sub(usize::from(has_lead) + 1);
    let start_byte = line
        .char_indices()
        .nth(start_char)
        .map_or(0, |(idx, _)| idx);
    let end_char = (start_char + body_cap).min(total_chars);
    let has_tail = end_char < total_chars;
    let end_byte = if has_tail {
        line.char_indices()
            .nth(end_char)
            .map_or(line.len(), |(idx, _)| idx)
    } else {
        line.len()
    };

    let mut text = String::with_capacity(end_byte - start_byte + 8);
    let lead_bytes = if has_lead {
        text.push('…');
        '…'.len_utf8()
    } else {
        0
    };
    text.push_str(&line[start_byte..end_byte]);
    if has_tail {
        text.push('…');
    }

    let shifted = spans
        .iter()
        .filter_map(|&(s, e)| {
            let cs = s.max(start_byte).min(end_byte);
            let ce = e.max(start_byte).min(end_byte);
            if ce > cs {
                let ns = lead_bytes + (cs - start_byte);
                let ne = lead_bytes + (ce - start_byte);
                if text.is_char_boundary(ns) && text.is_char_boundary(ne) {
                    return Some((ns, ne));
                }
            }
            None
        })
        .collect();

    (text, true, shifted)
}
