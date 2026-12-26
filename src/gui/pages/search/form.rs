//! Critérios da pesquisa avançada.
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use kit_rune::prelude::*;
use kit_rune::rune::{HasPopup, ScrollSpec};
use kit_rune::rune_kit::{
    Checkbox, Collapsible, ControlSize, DateValue, ScrollBar, Select, SelectOption, SelectState,
    Slider,
};

use super::{Criterion, SearchForm, date_of};
use crate::core::parallel::MAX_PARALLEL;
use crate::core::search_query::{ContentEncoding, ContentSearchMode, FileNameSearchMode};
use crate::gui::app::GtApp;
use crate::gui::controls::tool;
use crate::gui::icons;

/// Chaves dos campos de data, na ordem de `SearchForm::dates`.
pub(super) const DATE_KEYS: [&str; 6] = [
    "modified-from",
    "modified-to",
    "created-from",
    "created-to",
    "accessed-from",
    "accessed-to",
];

/// O que corrigir em um campo, em quantas linhas precisar.
fn complaint(k: &Kit, message: &str) -> El {
    // O erro de uma expressão regular aponta a posição na linha de cima.
    let font = if message.contains('\n') {
        k.ty.mono
    } else {
        k.ty.small
    };
    text(message)
        .key("search-error")
        .role("alert")
        .font(font)
        .color(k.c.danger.fg)
        .wrap()
}

/// Um campo com o nome em cima e, embaixo, o que corrigir. O erro do `Field` só cabe em uma linha,
/// e o de uma expressão regular ocupa várias.
fn labelled(k: &Kit, label: &str, control: El, error: Option<&str>) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(Field::new().label(label).control(control).build(k))
        .children(error.map(|message| complaint(k, message)))
}

/// Uma lista com as opções de um critério.
fn choice<T: Copy + PartialEq + 'static>(
    (k, layer): (&Kit, &mut Vec<El>),
    key: &str,
    label: &str,
    options: &[(T, &str)],
    current: T,
    open: (&SelectState, fn(&mut SearchForm) -> &mut SelectState),
    set: fn(&mut SearchForm, T),
) -> El {
    let values: Vec<T> = options.iter().map(|(value, _)| *value).collect();
    let chosen = values.iter().position(|value| *value == current);
    let select = Select::options(
        key,
        options
            .iter()
            .enumerate()
            .map(|(i, (_, label))| SelectOption::new(i.to_string(), *label)),
    )
    .label(label)
    .current(chosen.map(|i| i.to_string()).as_deref())
    .open_state(open.0, move |s: &mut GtApp| (open.1)(&mut s.adv_search))
    .on_choose(move |s: &mut GtApp, id, _| {
        if let Some(value) = id.parse().ok().and_then(|i: usize| values.get(i)) {
            set(&mut s.adv_search, *value);
            s.adv_search.error = None;
        }
    });
    labelled(k, label, select_field(select, k, layer), None)
}

/// Uma caixa ligada ao campo que `of` devolve.
fn check(
    k: &Kit,
    key: &'static str,
    label: &str,
    on: bool,
    of: fn(&mut SearchForm) -> &mut bool,
) -> El {
    Checkbox::new(on)
        .label(label)
        .on_toggle(move |s: &mut GtApp| {
            let value = of(&mut s.adv_search);
            *value = !*value;
        })
        .build(k)
        .key(key)
}

impl GtApp {
    /// O cartão com os critérios. Com `fills`, ele ocupa a altura que recebe e rola por dentro.
    pub(super) fn search_criteria(&self, k: &Kit, fills: bool, layer: &mut Vec<El>) -> El {
        let fields = col()
            .key("criteria")
            .w_full()
            .px(16.0)
            .py(16.0)
            .gap(16.0)
            .child(self.text_criteria(k, layer))
            .child(self.check_criteria(k))
            .child(self.more_criteria(k, layer));
        let fields = if fills {
            fields
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
                .grow(1.0)
                .min_h(0.0)
        } else {
            fields
        };
        let buttons = row()
            .w_full()
            .px(16.0)
            .py(12.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
            .child(
                primary(k, t!("Pesquisar", "Search"))
                    .icon(&icon::MAGNIFYING_GLASS)
                    .on_press(|s: &mut GtApp, tx: &mut Tx| s.start_search(tx))
                    .build(k)
                    .key("search-start"),
            )
            .child(
                Button::new(t!("Limpar", "Clear"))
                    .icon(&icons::BROOM)
                    .on_press(|s: &mut GtApp| {
                        s.adv_search = SearchForm {
                            more: s.adv_search.more,
                            ..Default::default()
                        };
                    })
                    .build(k)
                    .key("search-clear"),
            );
        panel(k).child(fields).child(buttons)
    }

    fn criterion_error(&self, at: Criterion) -> Option<&str> {
        let (wrong, message) = self.adv_search.error.as_ref()?;
        (*wrong == at).then_some(message.as_str())
    }

    /// Nome e conteúdo, cada um com o seu modo, e a codificação.
    fn text_criteria(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let f = &self.adv_search;
        let input = |key: &'static str,
                     label,
                     hint,
                     value,
                     at,
                     of: fn(&mut SearchForm) -> &mut TextEdit| {
            let error = self.criterion_error(at);
            let field = TextInput::new(value)
                .label(label)
                .placeholder(hint)
                .invalid(error.is_some())
                .width(None)
                .on_edit(move |s: &mut GtApp| of(&mut s.adv_search))
                .on_change(|s: &mut GtApp, _: &mut Tx| s.adv_search.error = None)
                .on_submit(|s: &mut GtApp, tx: &mut Tx| s.start_search(tx))
                .build(k)
                .key(key);
            labelled(k, label, field, error)
        };
        let name = input(
            "search-name",
            t!("Nome", "Name"),
            t!(
                "*.rs; *.toml · relatorio AND 2025",
                "*.rs; *.toml · report AND 2025"
            ),
            &f.name,
            Criterion::Name,
            |f| &mut f.name,
        );
        let contents = input(
            "search-contents",
            t!("Conteúdo", "Content"),
            t!(
                "Texto a procurar dentro dos arquivos",
                "Text to look for inside the files"
            ),
            &f.contents,
            Criterion::Contents,
            |f| &mut f.contents,
        );
        let name_mode = choice(
            (k, layer),
            "search-name-mode",
            t!("Modo do nome", "Name mode"),
            &[
                (
                    FileNameSearchMode::Wildcards,
                    t!("Curingas (* ? ; ,)", "Wildcards (* ? ; ,)"),
                ),
                (
                    FileNameSearchMode::Boolean,
                    t!("Booleano (AND OR NOT)", "Boolean (AND OR NOT)"),
                ),
                (
                    FileNameSearchMode::RegularExpression,
                    t!("Expressão regular", "Regular expression"),
                ),
            ],
            f.name_mode,
            (&f.selects[0], |f| &mut f.selects[0]),
            |f, mode| f.name_mode = mode,
        );
        let contents_mode = choice(
            (k, layer),
            "search-contents-mode",
            t!("Modo do conteúdo", "Content mode"),
            &[
                (ContentSearchMode::Literal, "Literal (SIMD)"),
                (ContentSearchMode::Boolean, t!("Booleano", "Boolean")),
                (
                    ContentSearchMode::RegularExpression,
                    t!("Regex linear (anti-ReDoS)", "Linear regex (anti-ReDoS)"),
                ),
            ],
            f.contents_mode,
            (&f.selects[1], |f| &mut f.selects[1]),
            |f, mode| f.contents_mode = mode,
        );
        let encoding = choice(
            (k, layer),
            "search-encoding",
            t!("Codificação", "Encoding"),
            &[
                (ContentEncoding::Automatic, t!("Automático", "Automatic")),
                (
                    ContentEncoding::AutoUtf8OrLatin1,
                    "Auto (UTF-8 → ISO-8859-1)",
                ),
                (ContentEncoding::Utf8, "UTF-8"),
                (ContentEncoding::Iso88591, "ISO-8859-1"),
                (ContentEncoding::Windows1252, "Windows-1252"),
                (ContentEncoding::Ibm850, "IBM850 (DOS)"),
            ],
            f.encoding,
            (&f.selects[2], |f| &mut f.selects[2]),
            |f, encoding| f.encoding = encoding,
        );
        grid(240.0).children([name, name_mode, contents, contents_mode, encoding])
    }

    fn check_criteria(&self, k: &Kit) -> El {
        let f = &self.adv_search;
        row()
            .w_full()
            .gaps(8.0, 24.0)
            .flex_wrap()
            .child(check(
                k,
                "search-subfolders",
                t!("Subpastas", "Subfolders"),
                f.subfolders,
                |f| &mut f.subfolders,
            ))
            .child(check(
                k,
                "search-case",
                t!("Diferenciar maiúsculas", "Match case"),
                f.match_case,
                |f| &mut f.match_case,
            ))
            .child(check(
                k,
                "search-word",
                t!("Palavra inteira", "Whole word"),
                f.whole_word,
                |f| &mut f.whole_word,
            ))
            .child(check(
                k,
                "search-hidden",
                t!("Ocultos", "Hidden files"),
                f.hidden,
                |f| &mut f.hidden,
            ))
            .child(check(
                k,
                "search-documents",
                "DOCX/XLSX/PPTX/PDF",
                f.documents,
                |f| &mut f.documents,
            ))
            .children(cfg!(target_os = "linux").then(|| {
                check(
                    k,
                    "search-index",
                    t!("Índice local (texto literal)", "Local index (literal text)"),
                    f.use_index,
                    |f| &mut f.use_index,
                )
            }))
    }

    /// Datas e threads, que ficam recolhidas.
    fn more_criteria(&self, k: &Kit, layer: &mut Vec<El>) -> El {
        let f = &self.adv_search;
        let mut content = grid(300.0).pt(12.0);
        // Montado só quando aberto: os calendários entram em `layer`.
        if f.more {
            let labels = [
                t!("Modificado de", "Modified from"),
                t!("Modificado até", "Modified to"),
                t!("Criado de", "Created from"),
                t!("Criado até", "Created to"),
                t!("Acessado de", "Accessed from"),
                t!("Acessado até", "Accessed to"),
            ];
            for first in [0, 2, 4] {
                let [from, to] = [first, first + 1].map(|i| self.date(k, i, labels[i], layer));
                // Um erro do período aparece embaixo dos dois campos.
                let error = [first, first + 1]
                    .into_iter()
                    .find_map(|i| self.criterion_error(Criterion::Date(i)));
                let pair = row().w_full().gap(8.0).child(from).child(to);
                let error = error.map(|message| complaint(k, message));
                content = content.child(col().w_full().gap(4.0).child(pair).children(error));
            }
            content = content.child(self.workers(k));
        }
        Collapsible::new(t!("Datas e threads", "Dates and threads"), f.more)
            .key("search-more")
            .ghost()
            .arrow_always()
            .arrow_glyph(&icon::CARET_RIGHT)
            .arrow_color(k.c.text_muted)
            .on_toggle(|s: &mut GtApp| s.adv_search.more = !s.adv_search.more)
            .child(content)
            .build(k)
    }

    /// O texto da data, lido só ao pesquisar, com o calendário no botão ao lado.
    fn date(&self, k: &Kit, i: usize, label: &str, layer: &mut Vec<El>) -> El {
        let key = DATE_KEYS[i];
        let calendar = &self.adv_search.calendars[i];
        // O campo em partes do Rune troca o dia enquanto a pessoa digita. Dele só o calendário vai
        // para a tela, preso ao elemento `-popover-trigger`.
        if calendar.is_picker_open() {
            let _ = date_field(calendar)
                .key(key)
                .label(label)
                .on_edit(move |s: &mut GtApp| &mut s.adv_search.calendars[i])
                .on_change(move |s: &mut GtApp, day| {
                    if let Some(d) = day {
                        let picked = format!("{:02}/{:02}/{:04}", d.day(), d.month(), d.year());
                        s.adv_search.dates[i].replace_text(picked);
                        s.adv_search.error = None;
                    }
                })
                .build(k, layer);
        }
        let open = tool(
            &icon::CALENDAR_BLANK,
            &tf!("Escolher data: {label}", "Choose date: {label}"),
        )
        .control_size(ControlSize::Small)
        .expanded(calendar.is_picker_open())
        .on_press(move |s: &mut GtApp, tx: &mut Tx| s.open_calendar(i, tx))
        .build(k)
        .has_popup(HasPopup::Dialog)
        .key(format!("{key}-picker"));
        let field = TextInput::new(&self.adv_search.dates[i])
            .label(label)
            .placeholder(t!("dd/mm/aaaa", "dd/mm/yyyy"))
            .invalid(self.criterion_error(Criterion::Date(i)).is_some())
            .width(None)
            .trailing(open)
            .on_edit(move |s: &mut GtApp| &mut s.adv_search.dates[i])
            .on_change(|s: &mut GtApp, _: &mut Tx| s.adv_search.error = None)
            .on_submit(|s: &mut GtApp, tx: &mut Tx| s.start_search(tx))
            .build(k)
            .key(key);
        let field = el()
            .key(format!("{key}-popover-trigger"))
            .w_full()
            .child(field);
        labelled(k, label, field, None).shrink().min_w(0.0)
    }

    /// Abre o calendário na data digitada ou, sem uma válida, em hoje.
    pub(super) fn open_calendar(&mut self, i: usize, tx: &mut Tx) {
        let day = |d: Date| DateValue::new(d.year().into(), d.month() as u8, d.day() as u8);
        let typed = date_of(&self.adv_search.dates[i]).ok().flatten();
        let calendar = &mut self.adv_search.calendars[i];
        calendar.set_value(typed.and_then(day));
        let today = TimeZone::system().to_datetime(Timestamp::now()).date();
        let shown = calendar.open_picker(day(today));
        let cell = format!("{}-calendar-day-{shown}", DATE_KEYS[i]);
        tx.focus(cell, tx.by_keys());
    }

    fn workers(&self, k: &Kit) -> El {
        let count = self.adv_search.workers;
        let shown = tf!("{} threads de leitura", "{} reader threads", count);
        let slider = Slider::new("search-workers", count as f32)
            .label("Threads")
            .hide_label()
            .range(1.0..=MAX_PARALLEL as f32)
            .step(1.0)
            .value_text(shown.as_str())
            .fill()
            .on_change(|s: &mut GtApp, value, _| {
                s.adv_search.workers = value.round() as usize;
            })
            .build(k);
        col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .justify_between()
                    .items_baseline()
                    .child(text("Threads").font(k.ty.ui_medium))
                    .child(text(shown).font(k.ty.small).color(k.c.text_muted)),
            )
            .child(slider)
    }
}
