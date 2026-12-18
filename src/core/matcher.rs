use crate::core::search_query::{SearchQueryError, has_word_boundaries};
use memchr::memmem::Finder;
use regex::{Regex, RegexBuilder};

/// Filename search with shell-style wildcards (`*` and `?`) and semicolon-separated alternatives.
/// Matches GT Files 2.15 semantics:
/// - `;` splits alternatives (trimmed, empty alternatives ignored)
/// - `\*` and `\?` are normalized to `*` and `?`; backslashes before other characters stay literal
/// - `.p*` / `.p?` shortcuts normalize to `*.p*` / `*.p?`
/// - Patterns without `*` or `?` match substrings; patterns with wildcards match the full name.
#[derive(Debug, Clone)]
pub struct FileSearchMatcher {
    alternatives: Vec<SinglePattern>,
}

#[derive(Debug, Clone)]
pub struct SinglePattern {
    kind: PatternKind,
    match_case: bool,
}

#[derive(Debug, Clone)]
enum PatternKind {
    Always,
    Substring(String),
    Suffix(String),
    Wildcard(Vec<char>),
}

impl FileSearchMatcher {
    pub fn is_match(file_name: &str, query: Option<&str>) -> bool {
        Self::compile(query, false).matches(file_name)
    }

    pub fn compile(query: Option<&str>, match_case: bool) -> Self {
        let alternatives = query
            .unwrap_or_default()
            .split([';', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|token| SinglePattern::compile(token, match_case))
            .collect();
        Self { alternatives }
    }

    pub fn matches(&self, file_name: &str) -> bool {
        if self.alternatives.is_empty() {
            return true;
        }
        self.alternatives.iter().any(|p| p.is_match(file_name))
    }
}

impl SinglePattern {
    /// Compiles a single pattern without splitting on `;` (used directly by Boolean name terms).
    pub fn compile(raw: &str, match_case: bool) -> Self {
        let normalized = normalize_pattern(raw.trim());
        if normalized.is_empty() || normalized == "*" {
            return Self {
                kind: PatternKind::Always,
                match_case,
            };
        }
        if !normalized.contains('*') && !normalized.contains('?') {
            let needle = if match_case {
                normalized
            } else {
                fold_upper(&normalized)
            };
            return Self {
                kind: PatternKind::Substring(needle),
                match_case,
            };
        }
        if let Some(suffix) = normalized.strip_prefix('*')
            && !suffix.contains(['*', '?'])
            && suffix.is_ascii()
        {
            return Self {
                kind: PatternKind::Suffix(if match_case {
                    suffix.into()
                } else {
                    suffix.to_ascii_uppercase()
                }),
                match_case,
            };
        }
        let chars: Vec<char> = if match_case {
            normalized.chars().collect()
        } else {
            normalized.chars().map(char_upper_single).collect()
        };
        Self {
            kind: PatternKind::Wildcard(chars),
            match_case,
        }
    }

    pub fn is_match(&self, value: &str) -> bool {
        match &self.kind {
            PatternKind::Always => true,
            PatternKind::Substring(needle) => {
                if self.match_case {
                    value.contains(needle.as_str())
                } else {
                    contains_case_insensitive(value, needle)
                }
            }
            PatternKind::Suffix(suffix) => {
                if self.match_case {
                    return value.ends_with(suffix);
                }
                let tail = &value.as_bytes()[value.len().saturating_sub(suffix.len())..];
                if tail.eq_ignore_ascii_case(suffix.as_bytes()) {
                    return true;
                }
                // Só o sufixo importa. "ı" e "ſ" também podem virar letras ASCII.
                if tail.is_ascii() {
                    return false;
                }
                let mut chars = value.chars().rev();
                suffix
                    .chars()
                    .rev()
                    .all(|ch| chars.next().map(char_upper_single) == Some(ch))
            }
            PatternKind::Wildcard(pattern) => wildcard_match(value, pattern, self.match_case),
        }
    }
}

pub fn normalize_pattern(input: &str) -> String {
    let mut normalized = String::with_capacity(input.len() + 1);
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && (next == '*' || next == '?')
        {
            normalized.push(next);
            chars.next();
            continue;
        }
        normalized.push(ch);
    }
    if normalized.starts_with('.') && (normalized.contains('*') || normalized.contains('?')) {
        normalized.insert(0, '*');
    }
    if normalized == "*.*" {
        return "*".to_string();
    }
    normalized
}

fn char_upper_single(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn fold_upper(s: &str) -> String {
    s.chars().map(char_upper_single).collect()
}

pub fn contains_case_insensitive(haystack: &str, upper_needle: &str) -> bool {
    if upper_needle.is_empty() {
        return true;
    }
    if upper_needle.is_ascii() {
        if contains_ascii_case_insensitive(haystack.as_bytes(), upper_needle.as_bytes()) {
            return true;
        }
        if !haystack.contains(['ı', 'ſ']) {
            return false;
        }
    } else if haystack.is_ascii() {
        return false;
    }
    fold_upper(haystack).contains(upper_needle)
}

/// Procura `upper_needle` (ASCII, em maiúsculas e não vazio) em `h` ignorando a caixa só das
/// letras ASCII. Vale para qualquer texto UTF-8: um byte ASCII nunca faz parte de outro caractere.
pub fn contains_ascii_case_insensitive(h: &[u8], upper_needle: &[u8]) -> bool {
    let n = upper_needle;
    if n.len() > h.len() {
        return false;
    }
    let Some(&first_upper) = n.first() else {
        return true;
    };
    let first_lower = first_upper.to_ascii_lowercase();
    let mut pos = 0;
    let limit = h.len() - n.len();
    while pos <= limit {
        let rel = if first_upper == first_lower {
            memchr::memchr(first_upper, &h[pos..=limit])
        } else {
            memchr::memchr2(first_upper, first_lower, &h[pos..=limit])
        };
        let Some(offset) = rel else { return false };
        let start = pos + offset;
        if h[start..start + n.len()].eq_ignore_ascii_case(n) {
            return true;
        }
        pos = start + 1;
    }
    false
}

/// Iterative backtracking wildcard match (no recursion, no exponential regex backtracking).
fn wildcard_match(value: &str, pattern: &[char], match_case: bool) -> bool {
    // Guardar o restante do iterador permite voltar ao último '*' sem criar um
    // vetor de caracteres para cada arquivo. '?' consome um caractere Unicode.
    let mut chars = value.chars();
    let mut next = chars.next();
    let mut pos = 0;
    let mut retry = None;
    while let Some(ch) = next {
        match pattern.get(pos) {
            Some('*') => {
                pos += 1;
                retry = Some((pos, chars.clone()));
                continue;
            }
            Some('?') => pos += 1,
            Some(&literal)
                if literal == ch || (!match_case && literal == char_upper_single(ch)) =>
            {
                pos += 1;
            }
            _ => {
                let Some((after_star, rest)) = &mut retry else {
                    return false;
                };
                pos = *after_star;
                chars = rest.clone();
                rest.next();
            }
        }
        next = chars.next();
    }
    pattern[pos..].iter().all(|&ch| ch == '*')
}

#[derive(Debug, Clone)]
pub(crate) enum NeedleMatcher {
    CaseSensitive(Box<Finder<'static>>),
    AsciiInsensitive {
        needle: Vec<u8>,
        rare_idx: usize,
        rare_lower: u8,
        rare_upper: u8,
    },
    UnicodeInsensitive(Regex),
}

pub(crate) fn ascii_freq_rank(b: u8) -> u16 {
    match b.to_ascii_lowercase() {
        b' ' | b'\t' => 1000,
        b'e' => 950,
        b'a' => 900,
        b'o' => 860,
        b'i' => 840,
        b's' => 820,
        b'r' => 800,
        b'n' => 780,
        b't' => 760,
        b'd' => 700,
        b'l' => 680,
        b'c' => 660,
        b'u' => 640,
        b'm' => 620,
        b'p' => 600,
        b'g' | b'f' | b'b' | b'v' | b'h' => 450,
        b'0'..=b'9' => 380,
        b'_' | b'-' | b'.' | b'/' | b'=' | b':' | b';' => 300,
        b'k' | b'w' | b'y' | b'j' | b'x' | b'z' | b'q' => 220,
        _ => 120,
    }
}

impl NeedleMatcher {
    pub(crate) fn new(needle: &str, match_case: bool) -> Result<Self, SearchQueryError> {
        if match_case {
            Ok(NeedleMatcher::CaseSensitive(Box::new(
                Finder::new(needle.as_bytes()).into_owned(),
            )))
        } else if needle.is_ascii() {
            let lower = needle.as_bytes().to_ascii_lowercase();
            let (rare_idx, &rare_lower) = lower
                .iter()
                .enumerate()
                .min_by_key(|&(_, &b)| ascii_freq_rank(b))
                .unwrap_or((0, &0));
            let rare_upper = rare_lower.to_ascii_uppercase();
            Ok(NeedleMatcher::AsciiInsensitive {
                needle: lower,
                rare_idx,
                rare_lower,
                rare_upper,
            })
        } else {
            let re = RegexBuilder::new(&regex::escape(needle))
                .case_insensitive(true)
                .unicode(true)
                .build()
                .map_err(|err| {
                    SearchQueryError(tf!(
                        "Erro ao preparar busca literal: {err}",
                        "Error preparing the literal search: {err}"
                    ))
                })?;
            Ok(NeedleMatcher::UnicodeInsensitive(re))
        }
    }

    /// Retorna `(start, end)` em bytes (limites UTF-8 válidos) da primeira ocorrência em `haystack`.
    /// Se `defer_unterminated_end` for verdadeiro e `whole_word` estiver ativo, ignora correspondências
    /// que tocam exatamente o fim de `haystack` até o próximo bloco ou EOF confirmar a fronteira da palavra.
    pub(crate) fn find_first_bounded(
        &self,
        haystack: &str,
        whole_word: bool,
        defer_unterminated_end: bool,
    ) -> Option<(usize, usize)> {
        let mut pos = 0usize;
        loop {
            let (start, end) = match self {
                NeedleMatcher::CaseSensitive(finder) => {
                    let h = haystack.as_bytes();
                    let n_len = finder.needle().len();
                    let rel = finder.find(&h[pos..])?;
                    let s = pos + rel;
                    (s, s + n_len)
                }
                NeedleMatcher::AsciiInsensitive {
                    needle,
                    rare_idx,
                    rare_lower,
                    rare_upper,
                } => {
                    let h = haystack.as_bytes();
                    if needle.is_empty() {
                        return Some((0, 0));
                    }
                    if needle.len() > h.len() {
                        return None;
                    }
                    let search_end = h.len() - needle.len() + *rare_idx;
                    let mut p = pos.max(*rare_idx);
                    let mut found = None;
                    while p <= search_end {
                        let rel = if *rare_lower == *rare_upper {
                            memchr::memchr(*rare_lower, &h[p..=search_end])
                        } else {
                            memchr::memchr2(*rare_lower, *rare_upper, &h[p..=search_end])
                        };
                        let Some(off) = rel else { break };
                        let hit_rare = p + off;
                        let s = hit_rare - *rare_idx;
                        let e = s + needle.len();
                        if h[s..e].eq_ignore_ascii_case(needle)
                            && haystack.is_char_boundary(s)
                            && haystack.is_char_boundary(e)
                        {
                            found = Some((s, e, hit_rare + 1));
                            break;
                        }
                        p = hit_rare + 1;
                    }
                    let (s, e, next_rare_pos) = found?;
                    if whole_word
                        && ((defer_unterminated_end && e == haystack.len())
                            || !has_word_boundaries(haystack, s, e))
                    {
                        pos = next_rare_pos;
                        if pos > search_end {
                            return None;
                        }
                        continue;
                    }
                    return Some((s, e));
                }
                NeedleMatcher::UnicodeInsensitive(re) => {
                    let m = re.find_at(haystack, pos)?;
                    (m.start(), m.end())
                }
            };

            if whole_word
                && ((defer_unterminated_end && end == haystack.len())
                    || !has_word_boundaries(haystack, start, end))
            {
                let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
                pos = start + step;
                if pos >= haystack.len() {
                    return None;
                }
                continue;
            }
            return Some((start, end));
        }
    }

    /// Retorna todas as ocorrências não sobrepostas `(start, end)` em `haystack`.
    pub(crate) fn find_all(&self, haystack: &str, whole_word: bool) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.append_matches(haystack, whole_word, 0, &mut out);
        out
    }

    pub(crate) fn append_matches(
        &self,
        haystack: &str,
        whole_word: bool,
        mut offset: usize,
        out: &mut Vec<(usize, usize)>,
    ) {
        while offset < haystack.len() {
            let sub = &haystack[offset..];
            let Some((rel_s, rel_e)) = self.find_first_bounded(sub, false, false) else {
                break;
            };
            let abs_s = offset + rel_s;
            let abs_e = offset + rel_e;
            if !whole_word || has_word_boundaries(haystack, abs_s, abs_e) {
                out.push((abs_s, abs_e));
                offset = abs_e.max(abs_s + 1);
            } else {
                let step = haystack[abs_s..].chars().next().map_or(1, char::len_utf8);
                offset = abs_s + step;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_reference_including_unicode_and_literal_stars() {
        fn matches(pattern: &[char], name: &[char]) -> bool {
            match pattern.split_first() {
                None => name.is_empty(),
                Some(('*', rest)) => (0..=name.len()).any(|i| matches(rest, &name[i..])),
                Some((ch, rest)) => {
                    !name.is_empty() && (*ch == '?' || *ch == name[0]) && matches(rest, &name[1..])
                }
            }
        }

        let symbols = ["", "*", "?", "s", "I", "ß", "Á", "😀"];
        let names = [
            "",
            "a",
            "s",
            "sſ",
            "ı",
            "ıS",
            "ß",
            "🦀á😀",
            "áá",
            "SI",
            "á*á?",
            "SS",
            "*?",
            "??",
            "😀",
        ];
        for case in [true, false] {
            let folded = |s: &str| -> Vec<_> {
                s.chars()
                    .map(|ch| if case { ch } else { char_upper_single(ch) })
                    .collect()
            };
            for a in symbols {
                for b in symbols {
                    for c in symbols {
                        let pattern = format!("{a}{b}{c}");
                        if !pattern.contains(['*', '?']) {
                            continue;
                        }
                        let compiled = SinglePattern::compile(&pattern, case);
                        let chars = folded(&pattern);
                        for name in names {
                            assert_eq!(
                                compiled.is_match(name),
                                matches(&chars, &folded(name)),
                                "{pattern:?} {name:?} case={case}"
                            );
                        }
                    }
                }
            }
        }
    }
}
