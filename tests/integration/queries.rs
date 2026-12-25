//! Filtro de nomes, texto literal, pesquisa booleana, expressão regular e intervalo de datas.
use jiff::civil::Date;
use std::time::{Duration, Instant};

use gt_files::core::matcher::FileSearchMatcher;
use gt_files::core::search_query::{
    CompiledSearchQuery, ContentEncoding, ContentSearchMode, DateRange, FileNameSearchMode,
    SearchQueryError, SearchRequest,
};

fn content(query: &str, mode: ContentSearchMode) -> Result<CompiledSearchQuery, SearchQueryError> {
    CompiledSearchQuery::compile(&SearchRequest {
        contents_query: query.into(),
        contents_mode: mode,
        ..Default::default()
    })
}

fn boolean_name(query: &str) -> Result<CompiledSearchQuery, SearchQueryError> {
    CompiledSearchQuery::compile(&SearchRequest {
        name_query: query.into(),
        name_mode: FileNameSearchMode::Boolean,
        ..Default::default()
    })
}

#[test]
fn name_patterns_accept_wildcards_alternatives_and_escapes() {
    let cases = [
        ("arq123.i", "arq*.i", true),
        ("arq123.ini", "arq*.i", false),
        ("arq.i.bak", "arq.i*", true),
        ("arq123.i", "arq.i*", false),
        ("meu.i123", "*.i*", true),
        ("meu.pdf", "*.i*", false),
        ("arquivo", "*.i*", false),
        ("aa.i", "*.i", true),
        ("bb.i", r"\*.i", true),
        ("aa.ico", "*.i", false),
        ("config.ini", "*.i", false),
        ("Relatorio-Final.PDF", "relatorio", true),
        ("a1.txt", "a?.txt", true),
        ("a12.txt", "a?.txt", false),
        ("programa.p", "*.p; .p*", true),
        ("programa.pg", "*.p; .p*", true),
        ("programa.prg", "*.p; .p*", true),
        ("programa.txt", "*.p; .p*", false),
        ("programa.p", "*.p", true),
        ("programa.pg", "*.p", false),
        ("programa.p", ".p*", true),
        ("programa.pg", ".p*", true),
        ("programa.prg", ".p*", true),
        ("programa", ".p*", false),
        ("programa.p", r".p\*", true),
        ("programa.pg", r".p\*", true),
        ("programa.p", r"\*.p\*", true),
        ("nota.XML", " ; *.p ;; *.xml; ; ", true),
        ("programa.txt", " ; ;; ; ", true),
        ("programa", ";;", true),
        ("relatorio-2026.txt", "Nota; relatorio", true),
        ("arquivo.txt", "Nota; relatorio", false),
        ("programa.pg", r".p\?", true),
        ("programa.p", r".p\?", false),
        ("programa.prg", r".p\?", false),
        ("NF1.xml", r"NF\?\*.xml", true),
        ("NF12.xml", r"NF\?\*.xml", true),
        ("NF.xml", r"NF\?\*.xml", false),
        // Vírgula separa como ponto e vírgula, e `*.*` aceita nome sem extensão.
        ("mod.m", "*.m, *.rs", true),
        ("Makefile", "*.*", true),
    ];

    for (name, pattern, expected) in cases {
        assert_eq!(
            FileSearchMatcher::is_match(name, Some(pattern)),
            expected,
            "is_match({name:?}, {pattern:?})"
        );
        let compiled = FileSearchMatcher::compile(Some(pattern), false);
        assert_eq!(
            compiled.matches(name),
            expected,
            "compiled({name:?}, {pattern:?})"
        );
    }
}

#[test]
fn name_pattern_can_match_case() {
    let case_sensitive = FileSearchMatcher::compile(Some("*.P; .PR*"), true);
    assert!(case_sensitive.matches("programa.P"));
    assert!(case_sensitive.matches("programa.PRG"));
    assert!(!case_sensitive.matches("programa.p"));
    assert!(!case_sensitive.matches("programa.prg"));
}

#[test]
fn backslash_before_a_common_character_is_literal() {
    let literal_slash = FileSearchMatcher::compile(Some(r"prefixo\nome"), false);
    assert!(literal_slash.matches(r"prefixo\nome.txt"));
    assert!(!literal_slash.matches("prefixonome.txt"));
}

#[test]
fn default_request_is_a_literal_search_without_criteria() {
    let defaults = SearchRequest::default();
    assert_eq!(defaults.contents_mode, ContentSearchMode::Literal);
    assert_eq!(defaults.content_encoding, ContentEncoding::Automatic);
    assert!((1..=32).contains(&defaults.content_workers));
    assert!(!defaults.has_criteria());
}

#[test]
fn literal_text_keeps_operators_and_compares_exact_characters() {
    let literal = content("Nota AND Fiscal", ContentSearchMode::Literal).unwrap();
    assert!(literal.is_literal_content());
    assert!(literal.matches_content("texto: NOTA AND FISCAL"));
    assert!(!literal.matches_content("Nota Fiscal"));

    let accented = content("café", ContentSearchMode::Literal).unwrap();
    assert!(!accented.matches_content("cafe\u{0301}"));
}

#[test]
fn literal_text_must_be_one_line_within_the_size_limit() {
    assert!(content("a\nb", ContentSearchMode::Literal).is_err());
    assert!(content(&"a".repeat(32_769), ContentSearchMode::Literal).is_err());
}

/// `NOT` antes de `AND` (escrito ou subentendido), `AND` antes de `OR`.
#[test]
fn boolean_query_follows_precedence_groups_and_quotes() {
    let precedence = boolean_name("Nota OR Fatura AND NOT Cancelada").unwrap();
    assert!(precedence.matches_name("Nota Cancelada.xml"));
    assert!(precedence.matches_name("Fatura.xml"));
    assert!(!precedence.matches_name("Fatura Cancelada.xml"));

    let group = boolean_name("(Nota OR Fatura) AND NOT Cancelada").unwrap();
    assert!(group.matches_name("Fatura.xml"));
    assert!(!group.matches_name("Nota Cancelada.xml"));

    let quoted = content(
        r#""valor \"especial\"" AND NOT "excluído""#,
        ContentSearchMode::Boolean,
    )
    .unwrap();
    assert!(quoted.matches_content("O valor \"especial\" existe"));
    assert!(!quoted.matches_content("O valor \"especial\" foi excluído"));
}

#[test]
fn semicolon_does_not_split_a_boolean_term() {
    let query = boolean_name("*.p;*.prg").unwrap();
    assert!(query.matches_name("a.p;b.prg"));
    assert!(!query.matches_name("a.p"));
}

/// "not" e "or" minúsculos são termos comuns.
#[test]
fn boolean_operators_are_upper_case_only() {
    let not = content("not found", ContentSearchMode::Boolean).unwrap();
    assert!(not.matches_content("it was not found"));
    assert!(!not.matches_content("it was found"));

    let or = boolean_name("or").unwrap();
    assert!(or.matches_name("ordem.txt"));
    assert!(!or.matches_name("nota.txt"));
}

#[test]
fn invalid_or_too_deep_boolean_queries_are_rejected() {
    let deep = format!("{}Nota{}", "(".repeat(65), ")".repeat(65));
    for bad in [
        "AND Nota",
        "Nota OR",
        "Nota AND",
        "NOT",
        "()",
        "(Nota OR Fiscal",
        "Nota)",
        "\"Nota",
        "\"\"",
        "Nota OR OR Fiscal",
        &deep,
    ] {
        assert!(boolean_name(bad).is_err(), "should reject {bad:?}");
    }
}

#[test]
fn boolean_or_preserves_case_and_word_semantics() {
    let mut req = SearchRequest {
        contents_query: "alpha OR beta OR gamma".into(),
        contents_mode: ContentSearchMode::Boolean,
        match_case: true,
        ..Default::default()
    };
    let q = CompiledSearchQuery::compile(&req).unwrap();
    assert!(q.matches_content("xgamma"));
    assert!(!q.matches_content("BETA"));
    req.whole_word = true;
    assert!(
        !CompiledSearchQuery::compile(&req)
            .unwrap()
            .matches_content("xgamma")
    );
}

/// O motor de regex é de tempo linear: o padrão que trava outros motores responde na hora.
#[test]
fn hostile_regex_answers_immediately() {
    let query = content("(a+)+$", ContentSearchMode::RegularExpression).unwrap();
    let start = Instant::now();
    assert!(!query.matches_content(&format!("{}!", "a".repeat(10_000))));
    assert!(start.elapsed() < Duration::from_millis(100));
}

/// `^` e `$` valem por linha no conteúdo, também com quebras CRLF.
#[test]
fn regex_anchors_work_per_line() {
    let query = content("^import .*;$", ContentSearchMode::RegularExpression).unwrap();
    assert!(query.matches_content("package a;\r\nimport java.util.List;\r\nclass A {}"));
    assert!(!query.matches_content("// import java.util.List;"));
}

#[test]
fn date_range_includes_both_ends_and_rejects_inversion() {
    let d1 = Date::constant(2025, 1, 1);
    let d2 = Date::constant(2025, 12, 31);
    let range = DateRange::new(Some(d1), Some(d2));
    assert!(range.matches_date(d1));
    assert!(range.matches_date(d2));
    assert!(!range.matches_date(Date::constant(2024, 12, 31)));
    assert!(!range.matches_date(Date::constant(2026, 1, 1)));
    assert!(
        DateRange::new(Some(d2), Some(d1))
            .validate("modificação")
            .is_err()
    );
}
