//! Um termo da consulta: texto literal ou nome com curingas.
use super::SearchQueryError;
use crate::core::matcher::{NeedleMatcher, SinglePattern};

/// Texto exato, com a caixa e a fronteira de palavra já resolvidas.
#[derive(Debug, Clone)]
pub(super) struct LiteralPattern {
    pub(super) text: String,
    pub(super) matcher: NeedleMatcher,
    whole_word: bool,
}

impl LiteralPattern {
    pub(super) fn new(
        text: &str,
        match_case: bool,
        whole_word: bool,
    ) -> Result<Self, SearchQueryError> {
        Ok(Self {
            text: text.to_owned(),
            matcher: NeedleMatcher::new(text, match_case)?,
            whole_word,
        })
    }

    pub(super) fn is_match(&self, value: &str) -> bool {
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

/// Um termo da pesquisa booleana.
#[derive(Debug, Clone)]
pub(super) enum TermMatcher {
    Wildcard(SinglePattern),
    Substring(LiteralPattern),
}

impl TermMatcher {
    pub(super) fn is_match(&self, value: &str) -> bool {
        match self {
            Self::Wildcard(p) => p.is_match(value),
            Self::Substring(pattern) => pattern.is_match(value),
        }
    }

    pub(super) fn append_matches(&self, value: &str, spans: &mut Vec<(usize, usize)>) {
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
