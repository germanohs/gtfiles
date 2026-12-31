//! Critérios combináveis. O formulário aceita datas locais como na pesquisa de arquivos.
use super::*;
use crate::core::search_query::DateRange;
use crate::gui::pages::search::date_of;
use db::{Context, Filter, Kind, Order, Outcome, Part};
use kit_rune::rune_kit::{Select, SelectOption};

#[derive(Default)]
pub(super) struct Form {
    pub(super) search: TextEdit,
    pub(super) open: Option<&'static str>,
    from: TextEdit,
    to: TextEdit,
    min_size: TextEdit,
    filter: Filter,
}

impl Form {
    pub(super) fn query(&self) -> Result<Filter, String> {
        let dates = DateRange::new(date_of(&self.from)?, date_of(&self.to)?);
        dates
            .validate(t!("conclusão", "completion"))
            .map_err(|e| e.to_string())?;
        let min_bytes = match self.min_size.text.trim() {
            "" => None,
            number => Some(
                number
                    .parse::<u64>()
                    .ok()
                    .and_then(|n| n.checked_mul(1 << 20))
                    .filter(|n| *n <= i64::MAX as u64)
                    .ok_or_else(|| {
                        t!(
                            "Use um tamanho inteiro em MiB, a partir de zero.",
                            "Use a whole number of MiB, starting at zero."
                        )
                        .to_string()
                    })?,
            ),
        };
        Ok(Filter {
            text: self.search.text.clone(),
            dates,
            min_bytes,
            ..self.filter.clone()
        })
    }

    fn criteria(&self) -> usize {
        let f = &self.filter;
        [
            f.kind.is_some(),
            f.outcome.is_some(),
            f.context.is_some(),
            f.scope.is_some(),
            f.order != Order::Recent,
            !self.from.text.is_empty(),
            !self.to.text.is_empty(),
            !self.min_size.text.is_empty(),
        ]
        .into_iter()
        .filter(|x| *x)
        .count()
    }

    fn select<T: Copy + PartialEq + 'static>(
        &self,
        kit: (&Kit, &mut Vec<El>),
        key: &'static str,
        title: &str,
        options: Vec<(T, &'static str)>,
        current: T,
        set: fn(&mut Filter, T),
    ) -> El {
        let (k, layer) = kit;
        let open = self.open == Some(key);
        let chosen = options.iter().position(|(v, _)| *v == current);
        let select = Select::options(
            key,
            options
                .iter()
                .enumerate()
                .map(|(i, (_, label))| SelectOption::new(i.to_string(), *label)),
        )
        .label(title)
        .current(chosen.map(|i| i.to_string()).as_deref())
        .open(open)
        .on_toggle(move |s: &mut GtApp| s.history_view.form.open = (!open).then_some(key))
        .on_close(|s: &mut GtApp| s.history_view.form.open = None)
        .on_choose(move |s: &mut GtApp, id: &str, _: &mut Tx| {
            let view = &mut s.history_view;
            view.form.open = None;
            if let Some((value, _)) = id.parse::<usize>().ok().and_then(|i| options.get(i)) {
                set(&mut view.form.filter, *value);
                view.filter_changed(false);
            }
        });
        Field::new()
            .label(title)
            .control(select_field(select, k, layer))
            .build(k)
    }
}

fn choices<T: Copy>(
    all: &'static [T],
    label: fn(T) -> &'static str,
    any: &'static str,
) -> Vec<(Option<T>, &'static str)> {
    std::iter::once((None, any))
        .chain(all.iter().map(|&x| (Some(x), label(x))))
        .collect()
}

impl HistoryView {
    fn search_edit(&mut self) -> &mut TextEdit {
        if self.selected.is_some() {
            &mut self.detail_search
        } else {
            &mut self.form.search
        }
    }

    pub(super) fn search_box(&self, k: &Kit, width: f32) -> El {
        let details = self.selected.is_some();
        let placeholder = if details {
            t!(
                "Buscar nos caminhos e erros desta operação",
                "Search paths and errors in this operation"
            )
        } else if width < 560.0 {
            t!("Buscar no histórico", "Search history")
        } else {
            t!(
                "Nome, caminho, destino ou erro",
                "Name, path, destination or error"
            )
        };
        let (value, key, name) = if details {
            (
                &self.detail_search,
                "history-line-query",
                shortcut!("Buscar nesta operação", "Search this operation", "F"),
            )
        } else {
            (
                &self.form.search,
                "history-query",
                shortcut!("Buscar no histórico", "Search history", "F"),
            )
        };
        let mut search = TextInput::new(value)
            .label(name)
            .placeholder(placeholder)
            .leading(icon(&icon::MAGNIFYING_GLASS, 16.0).color(k.c.text_muted))
            .on_edit(|s: &mut GtApp| s.history_view.search_edit())
            .on_change(|s: &mut GtApp, tx: &mut Tx| {
                s.history_view.filter_changed(true);
                tx.scroll_to_instant("history-scroll", 0.0, 0.0);
            })
            .on_submit(|s: &mut GtApp, _: &mut Tx| s.history_view.filter_changed(false))
            .width(None);
        if !value.text.is_empty() {
            search = search.trailing(
                tool(&icon::X, t!("Limpar busca", "Clear search"))
                    .control_size(ControlSize::Small)
                    .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                        s.history_view.search_edit().replace_text("");
                        s.history_view.filter_changed(false);
                        tx.scroll_to_instant("history-scroll", 0.0, 0.0);
                        s.focus = Some(key);
                    })
                    .build(k)
                    .key("history-clear-query"),
            );
        }
        search.build(k).min_w(0.0).key(key)
    }

    pub(super) fn search_bar(&self, k: &Kit, width: f32) -> El {
        let n = self.form.criteria();
        let name = if n > 0 {
            tf!("Filtros ({n})", "Filters ({n})")
        } else {
            t!("Filtros", "Filters").into()
        };
        row()
            .w_full()
            .items_center()
            .gap(8.0)
            .child(self.search_box(k, width).grow(1.0))
            .child(
                Button::new(name)
                    .icon(&icon::FUNNEL)
                    .pressed(self.expanded)
                    .on_press(|s: &mut GtApp, tx: &mut Tx| {
                        let view = &mut s.history_view;
                        view.expanded = !view.expanded;
                        view.form.open = None;
                        tx.scroll_to_instant("history-scroll", 0.0, 0.0);
                    })
                    .build(k)
                    .key("history-filters"),
            )
            .children((n > 0).then(|| {
                tool(&icons::BROOM, t!("Redefinir filtros", "Reset filters"))
                    .on_press(|s: &mut GtApp, tx: &mut Tx| {
                        let view = &mut s.history_view;
                        view.form = Form {
                            search: std::mem::take(&mut view.form.search),
                            ..Default::default()
                        };
                        view.filter_changed(false);
                        tx.scroll_to_instant("history-scroll", 0.0, 0.0);
                    })
                    .build(k)
                    .key("history-reset")
            }))
    }

    pub(super) fn filters(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> El {
        let form = &self.form;
        let f = &form.filter;
        let input = |key: &'static str,
                     name: &str,
                     hint: &str,
                     value: &TextEdit,
                     edit: fn(&mut Form) -> &mut TextEdit| {
            let field = TextInput::new(value)
                .label(name)
                .placeholder(hint)
                .width(None)
                .on_edit(move |s: &mut GtApp| edit(&mut s.history_view.form))
                .on_change(|s: &mut GtApp, _: &mut Tx| s.history_view.filter_changed(true))
                .on_submit(|s: &mut GtApp, _: &mut Tx| s.history_view.filter_changed(false))
                .build(k)
                .key(key);
            Field::new().label(name).control(field).build(k)
        };
        let date = t!("dd/mm/aaaa", "dd/mm/yyyy");
        let items = [
            form.select(
                (k, layer),
                "history-kind",
                t!("Operação", "Operation"),
                choices(Kind::ALL, results::kind_label, t!("Todas", "All")),
                f.kind,
                |f, v| f.kind = v,
            ),
            form.select(
                (k, layer),
                "history-outcome",
                t!("Resultado", "Outcome"),
                choices(Outcome::ALL, results::outcome_label, t!("Todos", "All")),
                f.outcome,
                |f, v| f.outcome = v,
            ),
            form.select(
                (k, layer),
                "history-scope",
                t!("Procurar em", "Search in"),
                choices(Part::ALL, results::part_label, t!("Tudo", "Everything")),
                f.scope,
                |f, v| f.scope = v,
            ),
            form.select(
                (k, layer),
                "history-context",
                t!("Execução", "Run as"),
                choices(Context::ALL, results::context_label, t!("Todas", "All")),
                f.context,
                |f, v| f.context = v,
            ),
            input("history-from", t!("De", "From"), date, &form.from, |f| {
                &mut f.from
            }),
            input("history-to", t!("Até", "Through"), date, &form.to, |f| {
                &mut f.to
            }),
            input(
                "history-min",
                t!("Mínimo (MiB)", "Minimum (MiB)"),
                "0",
                &form.min_size,
                |f| &mut f.min_size,
            ),
            form.select(
                (k, layer),
                "history-order",
                t!("Ordenar por", "Sort by"),
                vec![
                    (Order::Recent, t!("Mais recentes", "Newest first")),
                    (Order::Oldest, t!("Mais antigas", "Oldest first")),
                    (Order::Largest, t!("Maior volume", "Largest size")),
                    (Order::Longest, t!("Maior duração", "Longest time")),
                    (Order::Fastest, t!("Maior taxa", "Fastest rate")),
                ],
                f.order,
                |f, v| f.order = v,
            ),
        ];
        let columns = if width >= 820.0 { 4.0 } else { 2.0 };
        let item_w = ((width - 32.0 - 12.0 * (columns - 1.0)) / columns)
            .floor()
            .max(130.0);
        panel(k).w_full().padding(14.0).gap(10.0)
            .child(row().w_full().gaps(10.0,12.0).flex_wrap().children(
                items.into_iter().map(|item| col().w(item_w).min_w(0.0).child(item))))
            .child(text(t!("Combine palavras separadas por espaço. As datas incluem os dois dias e usam a conclusão da operação.",
                "Combine words with spaces. Dates include both days and refer to completion time."))
                .font(k.ty.small).color(k.c.text_muted).wrap())
    }
}
