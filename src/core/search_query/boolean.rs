//! Pesquisa booleana: leitura de `AND`, `OR`, `NOT`, aspas e parênteses, e a avaliação.
use std::slice::Iter;

use super::term::{LiteralPattern, TermMatcher};
use super::{MAX_BOOLEAN_CHARACTERS, SearchQueryError};
use crate::core::matcher::SinglePattern;

const MAX_PAREN_DEPTH: usize = 64;

/// Expressão com AND, OR, NOT e parênteses.
#[derive(Debug, Clone)]
pub(super) enum BooleanExpr {
    Term(TermMatcher),
    Not(Box<BooleanExpr>),
    And(Vec<BooleanExpr>),
    Or(Vec<BooleanExpr>),
}

impl BooleanExpr {
    pub(super) fn is_match(&self, value: &str) -> bool {
        match self {
            BooleanExpr::Term(m) => m.is_match(value),
            BooleanExpr::Not(inner) => !inner.is_match(value),
            BooleanExpr::And(items) => items.iter().all(|e| e.is_match(value)),
            BooleanExpr::Or(items) => items.iter().any(|e| e.is_match(value)),
        }
    }

    /// Cada termo, com `positive` falso dentro de NOT, na ordem que `eval` consome.
    pub(super) fn for_each_term<'a>(
        &'a self,
        positive: bool,
        f: &mut impl FnMut(&'a TermMatcher, bool),
    ) {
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
    pub(super) fn eval(&self, seen: &mut Iter<'_, bool>) -> bool {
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

/// Um pedaço da consulta e onde ele começa, para as mensagens de erro.
#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    text: String,
    position: usize,
    quoted: bool,
}

impl Token {
    fn new(kind: TokenKind, text: impl Into<String>, position: usize) -> Self {
        Self {
            kind,
            text: text.into(),
            position,
            quoted: false,
        }
    }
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

/// `allow_wildcards` vale para os termos sem aspas.
pub(super) fn parse_boolean(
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
        current: Token::new(TokenKind::End, "", 0),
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
        let Some(&ch) = self.chars.get(start) else {
            return Ok(Token::new(TokenKind::End, "", start));
        };
        self.pos += 1;
        match ch {
            '(' => return Ok(Token::new(TokenKind::Open, "(", start)),
            ')' => return Ok(Token::new(TokenKind::Close, ")", start)),
            '"' => return self.quoted_phrase(start),
            _ => {}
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
        Ok(Token::new(kind, term, start))
    }

    /// A frase até a aspa final. Uma `\` antes de aspa ou de outra `\` não entra no texto.
    fn quoted_phrase(&mut self, start: usize) -> Result<Token, SearchQueryError> {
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
                    quoted: true,
                    ..Token::new(TokenKind::Term, phrase, start)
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
        Err(Self::error_at(
            t!(
                "Falta fechar as aspas da frase",
                "Missing closing quote for the phrase"
            ),
            start,
        ))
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
