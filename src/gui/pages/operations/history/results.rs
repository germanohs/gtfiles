//! Resumo por operação e páginas de caminhos e ocorrências, sem ler os arquivos.
use super::*;
use crate::core::models::{count_label, format_datetime_full, format_datetime_short};
use db::{Context, Kind, Outcome, PAGE_SIZE, Part};
use kit_rune::rune::Icon;

pub(super) fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Copy => t!("Cópia", "Copy"),
        Kind::Move => t!("Movimentação", "Move"),
        Kind::Delete => t!("Exclusão", "Deletion"),
        Kind::Duplicate => t!("Duplicação", "Duplicate"),
        Kind::Rename => t!("Renomeação", "Rename"),
        Kind::Folder => t!("Nova pasta", "New folder"),
        Kind::File => t!("Novo arquivo", "New file"),
        Kind::Permissions => t!("Permissões", "Permissions"),
        Kind::Compress => t!("Compactação", "Compression"),
        Kind::Extract => t!("Extração", "Extraction"),
    }
}

fn glyph(kind: Kind) -> &'static Icon {
    match kind {
        Kind::Copy => &icon::COPY,
        Kind::Move => &icons::ARROW_SQUARE_OUT,
        Kind::Delete => &icon::TRASH,
        Kind::Duplicate => &icons::DUPLICATE,
        Kind::Rename => &icon::PENCIL_SIMPLE,
        Kind::Folder => &icons::FOLDER_PLUS,
        Kind::File => &icons::FILE_PLUS,
        Kind::Permissions => &icon::LOCK,
        Kind::Compress => &icons::ARCHIVE,
        Kind::Extract => &icons::PACKAGE,
    }
}

pub(super) fn outcome_label(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Completed => t!("Concluída", "Completed"),
        Outcome::Issues => t!("Com erros", "With errors"),
        Outcome::Canceled => t!("Cancelada", "Canceled"),
    }
}

pub(super) fn context_label(context: Context) -> &'static str {
    match context {
        Context::Regular => t!("Normal", "Normal"),
        Context::Admin => t!("Administrador", "Administrator"),
        Context::Undo => t!("Desfazer", "Undo"),
    }
}

pub(super) fn part_label(part: Part) -> &'static str {
    match part {
        Part::Origin => t!("Origem", "Source"),
        Part::Target => t!("Destino", "Destination"),
        Part::Issue => t!("Erro", "Error"),
        Part::Output => t!("Caminho criado", "Created path"),
    }
}

fn badge(k: &Kit, op: &Summary) -> El {
    let state = match op.outcome {
        Outcome::Completed => k.c.success,
        Outcome::Issues => k.c.warning,
        Outcome::Canceled => StateColors {
            bg: k.c.layer_02,
            fg: k.c.text_muted,
            ..k.c.info
        },
    };
    status(k, state, outcome_label(op.outcome)).shrink()
}

fn title(op: &Summary) -> String {
    let mut label = kind_label(op.kind).to_owned();
    if op.context != Context::Regular {
        label.push_str(" · ");
        label.push_str(context_label(op.context));
    }
    if let Some(path) = op.first.as_ref().or(op.target.as_ref()) {
        let name = path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(path);
        label.push_str(" · ");
        label.push_str(name);
    }
    if op.origins > 1 {
        label.push_str(&format!(" +{}", format_integer(op.origins as u64 - 1)));
    }
    label
}

fn metrics(op: &Summary, detailed: bool) -> String {
    let mut parts = vec![format_elapsed_precise(op.elapsed)];
    if let Some(bytes) = op.bytes.filter(|n| detailed || *n > 0) {
        parts.push(format_size(bytes));
    }
    if let Some(rate) = op.rate() {
        parts.push(fmt_rate(rate));
    }
    if detailed {
        if let Some(n) = op.files {
            parts.push(count_label(
                n,
                t!("arquivo", "file"),
                t!("arquivos", "files"),
            ));
        }
        if let Some(n) = op.folders {
            parts.push(count_label(
                n,
                t!("pasta", "folder"),
                t!("pastas", "folders"),
            ));
        }
    }
    if op.error_count > 0 {
        parts.push(count_label(
            op.error_count,
            t!("erro", "error"),
            t!("erros", "errors"),
        ));
    }
    parts.join("  ·  ")
}

fn card(k: &Kit, op: &Summary, width: f32) -> El {
    let id = op.id;
    let label = title(op);
    let date = format_datetime_short(Some(op.finished));
    let wide = width >= 740.0;
    let location = match (&op.first, &op.target) {
        (Some(from), Some(to)) => format!("{from}  →  {to}"),
        (Some(path), None) | (None, Some(path)) => path.clone(),
        _ => String::new(),
    };
    let details = tool(
        &icon::CARET_RIGHT,
        &tf!("Ver detalhes de {label}", "View details for {label}"),
    )
    .on_press(move |s: &mut GtApp, tx: &mut Tx| {
        s.history_view.open_detail(id);
        tx.scroll_to_instant("history-scroll", 0.0, 0.0);
        s.focus = Some("history-back");
    })
    .build(k)
    .key(format!("history-open-{id}"));
    let timing = metrics(op, false);
    let timing = if wide {
        timing
    } else {
        format!("{date}  ·  {timing}")
    };
    let head = row()
        .w_full()
        .items_center()
        .gap(10.0)
        .child(icon(glyph(op.kind), 18.0).color(k.c.text_accent).shrink())
        .child(
            text(label.as_str())
                .font(k.ty.ui_medium)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(wide.then(|| {
            text(date.as_str())
                .font(k.ty.small)
                .color(k.c.text_muted)
                .shrink()
        }))
        .child(badge(k, op))
        .child(details);
    panel(k)
        .key(format!("history-record-{id}"))
        .label(label)
        .role("group")
        .w_full()
        .px(14.0)
        .py(9.0)
        .gap(4.0)
        .child(head)
        .child(text(location.as_str()).truncate().w_full().help(location))
        .child(text(timing).font(k.ty.small).color(k.c.text_muted).wrap())
}

impl HistoryView {
    pub(super) fn results(&self, k: &Kit, width: f32, recording: bool) -> El {
        let mut body = col().w_full().gap(8.0);
        if !recording {
            body = body.child(
                text(t!(
                    "Gravação pausada. Você pode consultar os registros anteriores.",
                    "Recording paused. You can still search previous records."
                ))
                .color(k.c.text_muted)
                .wrap(),
            );
        }
        let Some(data) = &self.list else {
            return body.child(text(t!("Consultando…", "Searching…")).color(k.c.text_muted));
        };
        if data.total == 0 {
            let (title, detail) = if data.high_id > 0 {
                (
                    t!("Nenhuma correspondência", "No matches"),
                    t!(
                        "Tente outras palavras ou redefina os filtros.",
                        "Try different words or reset the filters."
                    ),
                )
            } else {
                (
                    t!("Histórico vazio", "No history yet"),
                    t!(
                        "Ao terminar, as operações gravadas aparecerão aqui. Os registros ficam neste computador até você removê-los.",
                        "Recorded operations appear here when finished. Records stay on this computer until you remove them."
                    ),
                )
            };
            return body.child(empty(k, &icon::CLOCK, title, detail).w_full().padding(8.0));
        }
        let total = format_integer(data.total as u64);
        let count = if data.total == 1 {
            t!("1 operação", "1 operation").to_string()
        } else {
            tf!("{total} operações", "{total} operations")
        };
        body.child(
            text(if self.pending {
                t!("Consultando…", "Searching…").into()
            } else {
                count
            })
            .font(k.ty.small)
            .color(k.c.text_muted)
            .role("status"),
        )
        .children(data.items.iter().map(|op| card(k, op, width)))
    }

    pub(super) fn detail_header(&self, k: &Kit, op: &Summary, width: f32) -> El {
        let id = op.id;
        let copy_label = if self
            .lines
            .as_ref()
            .is_some_and(|page| page.total > PAGE_SIZE)
        {
            t!("Copiar página", "Copy page")
        } else if !self.detail_search.text.trim().is_empty() {
            t!("Copiar resultado", "Copy result")
        } else {
            t!("Copiar detalhes", "Copy details")
        };
        let copy = |s: &mut GtApp, tx: &mut Tx| {
            if let Some(text) = s.history_view.detail_text() {
                s.copy_text(tx, text);
                s.toast(t!("Dados copiados.", "Details copied."), ToastKind::Success);
            }
        };
        let remove = move |s: &mut GtApp| s.modal = Some(Modal::EraseHistory(Erase::One(id)));
        let remove_label = t!("Remover registro…", "Remove record…");
        let (copy, remove) = if width >= 540.0 {
            (
                Button::new(copy_label)
                    .icon(&icon::COPY)
                    .disabled(
                        self.lines.is_none()
                            || self.pending
                            || self.refresh
                            || self.error.is_some(),
                    )
                    .on_press(copy)
                    .build(k),
                Button::new(remove_label)
                    .variant(ButtonVariant::Ghost)
                    .disabled(self.deleting)
                    .on_press(remove)
                    .build(k),
            )
        } else {
            (
                tool(&icon::COPY, copy_label)
                    .disabled(
                        self.lines.is_none()
                            || self.pending
                            || self.refresh
                            || self.error.is_some(),
                    )
                    .on_press(copy)
                    .build(k),
                tool(&icon::TRASH, remove_label)
                    .disabled(self.deleting)
                    .on_press(remove)
                    .build(k),
            )
        };
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                Button::new(t!("Voltar", "Back"))
                    .icon(&icon::ARROW_LEFT)
                    .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                        s.history_view.back();
                        tx.focus_when_shown(format!("history-open-{id}"), false);
                    })
                    .build(k)
                    .key("history-back"),
            )
            .child(el().grow(1.0))
            .child(copy.key("history-copy"))
            .child(remove.key("history-remove"))
    }

    fn detail_text(&self) -> Option<String> {
        let op = self.selected.as_ref()?;
        let page = self.lines.as_ref()?;
        let mut lines = vec![
            title(op),
            outcome_label(op.outcome).into(),
            format!(
                "{}  →  {}",
                format_datetime_full(Some(op.started)),
                format_datetime_full(Some(op.finished))
            ),
            metrics(op, true),
        ];
        for item in &page.items {
            lines.push(format!("{}  {}", part_label(item.part), item.value));
        }
        Some(lines.join("\n"))
    }

    pub(super) fn details(&self, k: &Kit, op: &Summary) -> El {
        let start = format_datetime_full(Some(op.started));
        let end = format_datetime_full(Some(op.finished));
        let mut body = col()
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(badge(k, op))
                    .child(
                        text(title(op))
                            .font(k.ty.ui_medium)
                            .wrap_anywhere()
                            .min_w(0.0)
                            .grow(1.0),
                    ),
            )
            .child(
                text(tf!(
                    "Início  {start}    ·    Fim  {end}",
                    "Start  {start}    ·    End  {end}"
                ))
                .font(k.ty.small)
                .wrap(),
            )
            .child(text(metrics(op, true)).font(k.ty.small).wrap());
        if op.error_count > db::MAX_ISSUES as u64 {
            body = body.child(
                text(tf!(
                    "Primeiras {} mensagens de erro.",
                    "First {} error messages.",
                    db::MAX_ISSUES
                ))
                .font(k.ty.small)
                .color(k.c.warning.fg)
                .wrap(),
            );
        }
        let Some(page) = &self.lines else {
            return body.child(text(t!("Carregando…", "Loading…")));
        };
        if !self.detail_search.text.trim().is_empty() {
            let status = if self.pending || self.refresh {
                t!("Consultando…", "Searching…").into()
            } else if page.total == 0 {
                t!(
                    "Nenhum campo encontrado. Tente outro termo ou limpe a busca.",
                    "No matching fields. Try another term or clear the search."
                )
                .into()
            } else {
                count_label(
                    page.total as u64,
                    t!("correspondência", "match"),
                    t!("correspondências", "matches"),
                )
            };
            body = body.child(
                text(status)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .role("status")
                    .wrap(),
            );
        }
        body.children(page.items.iter().enumerate().map(|(index, line)| {
            let name = part_label(line.part);
            let ink = if line.part == Part::Issue {
                k.c.warning.fg
            } else {
                k.c.text_muted
            };
            let copy = tool(
                &icon::COPY,
                &tf!("Copiar campo · {name}", "Copy field · {name}"),
            )
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                if let Some(line) = s
                    .history_view
                    .lines
                    .as_ref()
                    .and_then(|p| p.items.get(index))
                {
                    s.copy_text(tx, line.value.clone());
                    s.toast(t!("Texto copiado.", "Text copied."), ToastKind::Success);
                }
            })
            .build(k)
            .key(format!("copy-history-line-{index}"));
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .py(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(text(name).font(k.ty.small).color(ink))
                        .child(text(line.value.as_str()).wrap_anywhere().w_full()),
                )
                .child(copy)
        }))
    }

    pub(super) fn pager(&self, k: &Kit) -> Option<El> {
        if self.error.is_some() {
            return None;
        }
        let (page, total) = if self.selected.is_some() {
            let data = self.lines.as_ref()?;
            (data.number, data.total)
        } else {
            let data = self.list.as_ref()?;
            (data.number, data.total)
        };
        let pages = total.div_ceil(PAGE_SIZE);
        if pages <= 1 {
            return None;
        }
        let nav = |next: bool| {
            let (glyph, label, key, disabled) = if next {
                (
                    &icon::CARET_RIGHT,
                    t!("Próxima página", "Next page"),
                    "history-next",
                    page + 1 >= pages,
                )
            } else {
                (
                    &icon::CARET_LEFT,
                    t!("Página anterior", "Previous page"),
                    "history-prev",
                    page == 0,
                )
            };
            tool(glyph, label)
                .disabled(disabled || self.pending)
                .on_press(move |s: &mut GtApp, tx: &mut Tx| {
                    let view = &mut s.history_view;
                    let number = if next {
                        page + 1
                    } else {
                        page.saturating_sub(1)
                    };
                    if view.selected.is_some() {
                        view.detail_page = number;
                    } else {
                        view.page = number;
                    }
                    view.invalidate();
                    tx.scroll_to_instant("history-scroll", 0.0, 0.0);
                })
                .build(k)
                .key(key)
        };
        Some(
            row()
                .w_full()
                .justify_center()
                .items_center()
                .gap(12.0)
                .child(nav(false))
                .child(
                    text(tf!("Página {} de {pages}", "Page {} of {pages}", page + 1))
                        .font(k.ty.small),
                )
                .child(nav(true)),
        )
    }
}
