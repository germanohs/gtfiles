//! Português e inglês: a escolha do idioma, os números, as datas e os textos que o Rune escreve.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rune::Label;
use rune_kit::{DateField, DateFieldState, DateLabels};

/// O idioma da interface. Quem guarda a escolha é o [`Ui`](crate::Ui).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Portuguese,
    English,
    /// Português se o sistema estiver em português; inglês nos outros casos.
    System,
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_language(language: Language) {
    let english = match language {
        Language::Portuguese => false,
        Language::English => true,
        Language::System => !rune::system_languages()
            .first()
            .is_some_and(|tag| tag.starts_with("pt")),
    };
    ENGLISH.store(english, Relaxed);
    rune::labels::set_locale(t("pt-BR", "en"));
}

/// O texto no idioma em uso: `t("Salvar", "Save")`.
pub fn t<'a>(portuguese: &'a str, english: &'a str) -> &'a str {
    if ENGLISH.load(Relaxed) {
        english
    } else {
        portuguese
    }
}

/// Número no idioma em uso: `number(1234.56, 1)` é `1.234,6` em português e `1,234.6` em inglês.
pub fn number(value: impl Into<f64>, places: usize) -> String {
    let value: f64 = value.into();
    let digits = format!("{:.places$}", value.abs());
    let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));
    // Um negativo que arredonda para zero sai sem sinal.
    let negative = value < 0.0 && digits.bytes().any(|b| (b'1'..=b'9').contains(&b));
    let (thousands, decimal) = (t(".", ","), t(",", "."));
    let mut out = String::from(if negative { "-" } else { "" });
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push_str(thousands);
        }
        out.push(digit);
    }
    if !fraction.is_empty() {
        out.push_str(decimal);
        out.push_str(fraction);
    }
    out
}

/// Um campo de data com o calendário no idioma em uso; em português, dia/mês/ano.
pub fn date_field(state: &DateFieldState) -> DateField {
    if ENGLISH.load(Relaxed) {
        return DateField::new(state).locale("en");
    }
    let labels = DateLabels::new()
        .months([
            "janeiro",
            "fevereiro",
            "março",
            "abril",
            "maio",
            "junho",
            "julho",
            "agosto",
            "setembro",
            "outubro",
            "novembro",
            "dezembro",
        ])
        .months_short([
            "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
        ])
        .weekdays_short(["D", "S", "T", "Q", "Q", "S", "S"])
        .weekdays_full([
            "domingo",
            "segunda-feira",
            "terça-feira",
            "quarta-feira",
            "quinta-feira",
            "sexta-feira",
            "sábado",
        ])
        .month_title_pattern("{month} de {year}")
        .day_label_pattern("{weekday}, {day} de {month} de {year}")
        .prev_year("Ano anterior")
        .prev_month("Mês anterior")
        .next_month("Próximo mês")
        .next_year("Próximo ano")
        .calendar("Calendário")
        .choose_date("Escolher data")
        .year("Ano")
        .month("Mês")
        .day("Dia")
        .empty("Vazio")
        .year_placeholder("aaaa")
        .month_placeholder("mm")
        .day_placeholder("dd");
    DateField::new(state).locale("pt-BR").labels(labels)
}

/// Menu de contexto dos campos, botões da janela, fechar e afins. `None` mantém o inglês.
pub(crate) fn label(label: Label<'_>) -> Option<String> {
    if ENGLISH.load(Relaxed) {
        return None;
    }
    Some(match label {
        Label::Cut => "Recortar".into(),
        Label::Copy => "Copiar".into(),
        Label::Paste => "Colar".into(),
        Label::SelectAll => "Selecionar tudo".into(),
        Label::Undo => "Desfazer".into(),
        Label::Redo => "Refazer".into(),
        Label::Minimize => "Minimizar".into(),
        Label::Maximize => "Maximizar".into(),
        Label::Restore => "Restaurar".into(),
        Label::Close => "Fechar".into(),
        Label::Cancel => "Cancelar".into(),
        Label::Clear => "Limpar".into(),
        Label::Loading => "Carregando".into(),
        Label::OpenLink => "Abrir link".into(),
        Label::CopyLink => "Copiar link".into(),
        Label::ContextMenu => "Menu de contexto".into(),
        Label::TextInput => "Campo de texto".into(),
        Label::PasswordInput => "Campo de senha".into(),
        Label::Search(_) => "Buscar".into(),
        Label::NoMatches => "Nenhum resultado".into(),
        Label::ResizeColumn(name) => format!("Redimensionar a coluna {name}"),
        Label::ResizeColumnHint => "Use as setas para mudar a largura".into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Um teste só: o idioma vale para o processo inteiro.
    #[test]
    fn numbers_and_labels_follow_the_language() {
        let cases = [
            (20000.0, 0, "20.000"),
            (14.26, 1, "14,3"),
            (999.0, 0, "999"),
            (1234567.891, 2, "1.234.567,89"),
            (-1500.0, 0, "-1.500"),
            (-0.04, 1, "0,0"),
        ];
        for (value, places, expected) in cases {
            assert_eq!(number(value, places), expected);
        }
        assert_eq!(t("Salvar", "Save"), "Salvar");
        assert_eq!(label(Label::Copy).as_deref(), Some("Copiar"));

        set_language(Language::English);
        assert_eq!(number(1234567.891, 2), "1,234,567.89");
        assert_eq!(t("Salvar", "Save"), "Save");
        assert_eq!(label(Label::Copy), None);
        assert_eq!(rune::labels::locale().as_deref(), Some("en"));

        set_language(Language::Portuguese);
        assert_eq!(number(14.26, 1), "14,3");
        assert_eq!(rune::labels::locale().as_deref(), Some("pt-BR"));
    }
}
