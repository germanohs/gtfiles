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
        let Some(q) = query else { return true };
        if q.trim().is_empty() {
            return true;
        }
        if !q.contains([';', ',']) {
            let pattern = SinglePattern::compile(q, false);
            return pattern.is_match(file_name);
        }
        let mut has_pattern = false;
        for token in q.split([';', ',']).map(str::trim).filter(|s| !s.is_empty()) {
            has_pattern = true;
            if SinglePattern::compile(token, false).is_match(file_name) {
                return true;
            }
        }
        !has_pattern
    }

    pub fn compile(query: Option<&str>, match_case: bool) -> Self {
        let Some(q) = query else {
            return Self {
                alternatives: Vec::new(),
            };
        };
        if q.trim().is_empty() {
            return Self {
                alternatives: Vec::new(),
            };
        }
        let alternatives: Vec<SinglePattern> = q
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
        if normalized.is_empty() {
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
            && !suffix.contains(['*','?']) && suffix.is_ascii() {
            return Self { kind: PatternKind::Suffix(suffix.into()), match_case };
        }
        let chars: Vec<char> = if match_case {
            normalized.chars().collect()
        } else {
            normalized
                .chars()
                .map(char_upper_single)
                .collect()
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
                if self.match_case { value.ends_with(suffix) }
                else if value.is_ascii() {
                    value.as_bytes()[value.len().saturating_sub(suffix.len())..].eq_ignore_ascii_case(suffix.as_bytes())
                } else { fold_upper(value).ends_with(&suffix.to_ascii_uppercase()) }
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
    if haystack.is_ascii() && upper_needle.is_ascii() {
        return contains_ascii_case_insensitive(haystack.as_bytes(), upper_needle.as_bytes());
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
    let first_upper = n[0];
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
    let val_chars: Vec<char> = if match_case {
        value.chars().collect()
    } else {
        value.chars().map(char_upper_single).collect()
    };
    let mut vi = 0usize;
    let mut pi = 0usize;
    let mut star_idx: Option<usize> = None;
    let mut resume_vi = 0usize;

    while vi < val_chars.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == val_chars[vi]) {
            pi += 1;
            vi += 1;
            continue;
        }
        if pi < pattern.len() && pattern[pi] == '*' {
            star_idx = Some(pi);
            pi += 1;
            resume_vi = vi;
            continue;
        }
        if let Some(s) = star_idx {
            pi = s + 1;
            resume_vi += 1;
            vi = resume_vi;
            continue;
        }
        return false;
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}
