//! Consulta em segundo plano. A versão invalida respostas de filtros ou páginas anteriores.
mod filters;
mod results;
#[cfg(test)]
mod tests;

use super::*;
use crate::app::history::{self as db, Erase, Reply, Summary};
use crate::gui::app::ToastKind;
use crate::gui::pages::Page as Shown;
use kit_rune::rune::WakeKey;
use kit_rune::rune_kit::Switch;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct HistoryView {
    pub(in crate::gui) visible: bool,
    form: filters::Form,
    expanded: bool,
    list: Option<db::Page<Summary>>,
    selected: Option<Summary>,
    detail_search: TextEdit,
    lines: Option<db::Page<db::Line>>,
    page: usize,
    detail_page: usize,
    version: u64,
    was_open: bool,
    pending: bool,
    editing: Option<Instant>,
    refresh: bool,
    deleting: bool,
    error: Option<String>,
    save_error: Option<String>,
}

impl HistoryView {
    pub(in crate::gui) fn changed_database(&mut self) {
        self.save_error = None;
        self.list = None;
        self.page = 0;
        self.deleting = false;
        self.back();
    }

    fn invalidate(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.pending = false;
        self.refresh = true;
        self.error = None;
    }

    fn filter_changed(&mut self, debounce: bool) {
        if self.selected.is_some() {
            self.detail_page = 0;
        } else {
            self.page = 0;
        }
        self.editing = debounce.then(Instant::now);
        self.invalidate();
    }

    fn back(&mut self) {
        self.selected = None;
        self.detail_search = TextEdit::default();
        self.lines = None;
        self.invalidate();
    }

    fn open_detail(&mut self, id: i64) {
        self.selected = self
            .list
            .as_ref()
            .and_then(|p| p.items.iter().find(|s| s.id == id))
            .cloned();
        self.detail_page = 0;
        self.lines = None;
        // Quando um lote ocupa várias páginas, já mostre a linha encontrada.
        // Vários termos podem estar em campos distintos de uma mesma operação.
        let text = self.form.search.text.trim();
        if self
            .selected
            .as_ref()
            .is_some_and(|op| op.origins >= db::PAGE_SIZE || op.error_count >= db::PAGE_SIZE as u64)
            && text.split_whitespace().count() == 1
        {
            self.detail_search.replace_text(text);
        }
        self.invalidate();
    }

    fn apply(&mut self, reply: Reply) {
        match reply {
            Reply::Saved => {
                if self.selected.is_none() {
                    self.refresh = true;
                }
            }
            Reply::Expired | Reply::Erased => {
                self.deleting = false;
                self.list = None;
                self.back();
            }
            Reply::WriteFailed(message) => {
                self.deleting = false;
                self.save_error = Some(message);
            }
            Reply::List(version, result) if version == self.version => {
                self.pending = false;
                match result {
                    Ok(page) => {
                        self.page = page.number;
                        self.list = Some(page);
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Reply::Details(version, result) if version == self.version => {
                self.pending = false;
                match result {
                    Ok(page) if page.high_id == 0 => {
                        // O registro foi removido em outra janela.
                        self.list = None;
                        self.back();
                    }
                    Ok(page) => {
                        self.detail_page = page.number;
                        self.lines = Some(page);
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            _ => {}
        }
    }
}

impl GtApp {
    pub(in crate::gui) fn open_history(&mut self) {
        self.select_page(Shown::Operations);
        let view = &mut self.history_view;
        view.visible = true;
        view.back();
        let text = &mut view.form.search;
        text.set_selection(0, text.text.len());
        self.focus = Some("history-query");
    }

    pub(in crate::gui) fn history_key(
        &mut self,
        ev: &kit_rune::rune::KeyEvent,
        command: char,
    ) -> bool {
        if command == 'h' && ev.mods.shift {
            self.open_history();
            return true;
        }
        if self.page != Shown::Operations || !self.history_view.visible {
            return false;
        }
        if command == 'f' && !ev.mods.shift {
            if self.history_view.selected.is_some() {
                let field = &mut self.history_view.detail_search;
                field.set_selection(0, field.text.len());
                self.focus = Some("history-line-query");
            } else {
                self.open_history();
            }
            return true;
        }
        let view = &mut self.history_view;
        match ev.key {
            kit_rune::rune::Key::Function(5) => view.invalidate(),
            kit_rune::rune::Key::Escape if !view.detail_search.text.is_empty() => {
                view.detail_search.replace_text("");
                view.filter_changed(false);
            }
            kit_rune::rune::Key::Escape if view.selected.is_some() => view.back(),
            kit_rune::rune::Key::Escape if view.expanded => view.expanded = false,
            _ => return false,
        }
        true
    }

    pub(in crate::gui) fn poll_history(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        let open = self.page == Shown::Operations && self.history_view.visible;
        let Some(history) = &self.ctrl.history else {
            return false;
        };
        let mut notice = None;
        for reply in history.replies().collect::<Vec<_>>() {
            if let Reply::Configured(result) = reply {
                self.history_configured(result);
                changed = true;
                continue;
            }
            let view = &mut self.history_view;
            match &reply {
                Reply::WriteFailed(err) if view.save_error.as_ref() != Some(err) => {
                    notice = Some(Notice::error(tf!(
                        "Falha ao atualizar o histórico. {err}",
                        "Could not update history. {err}"
                    )));
                }
                Reply::Erased => {
                    notice = Some(Notice::success(t!(
                        "Histórico atualizado.",
                        "History updated."
                    )))
                }
                _ => {}
            }
            view.apply(reply);
            changed = true;
        }
        if let Some(notice) = notice {
            self.ui.notify(notice, tx);
        }
        let view = &mut self.history_view;
        let history = self.ctrl.history.as_ref().unwrap();
        if !open {
            view.was_open = false;
            view.form.open = None;
            return changed;
        }
        if !view.was_open {
            view.was_open = true;
            view.invalidate();
        }
        if !view.refresh || view.pending {
            return changed;
        }
        if let Some(at) = view.editing
            && let Some(left) = Duration::from_millis(200).checked_sub(at.elapsed())
        {
            tx.wake_after_key(WakeKey::new(7), left + Duration::from_millis(1));
            return changed;
        }
        view.refresh = false;
        view.editing = None;
        view.version = view.version.wrapping_add(1);
        let sent = if let Some(op) = &view.selected {
            history.details(
                view.version,
                op.id,
                view.detail_page,
                view.detail_search.text.clone(),
            )
        } else {
            match view.form.query() {
                Ok(query) => history.list(view.version, query, view.page),
                Err(message) => {
                    view.error = Some(message);
                    return true;
                }
            }
        };
        view.pending = sent;
        if !sent {
            view.error = Some(t!("Consulta indisponível.", "Query unavailable.").into());
        }
        true
    }

    pub(in crate::gui) fn erase_history(&mut self, what: Erase) {
        self.modal = None;
        if self.ctrl.history.as_ref().is_some_and(|h| h.erase(what)) {
            self.history_view.deleting = true;
        } else {
            self.toast(
                t!(
                    "Não foi possível limpar o histórico.",
                    "Could not clear history."
                ),
                ToastKind::Error,
            );
        }
    }

    pub(super) fn operations_header(&self, k: &Kit, width: f32) -> El {
        let view = &self.history_view;
        let tab = |is_history: bool, key: &'static str, name: &str| {
            Button::new(name)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .pressed(view.visible == is_history)
                .on_press(move |s: &mut GtApp| {
                    if is_history {
                        s.open_history();
                    } else {
                        s.history_view.visible = false;
                    }
                })
                .build(k)
                .key(key)
        };
        let mut bar = row()
            .w_full()
            .items_center()
            .gap(4.0)
            .child(tab(false, "session-tab", t!("Sessão", "Session")))
            .child(
                tab(true, "history-tab", t!("Histórico", "History")).help(shortcut!(
                    "Histórico de operações",
                    "Operation history",
                    "Shift+H"
                )),
            )
            .child(el().grow(1.0));
        if !view.visible {
            return bar.children(self.clear_session_button(k));
        }
        let recording = self.ctrl.state.settings.record_history;
        let name = if width >= 660.0 {
            t!("Gravar histórico", "Record history")
        } else {
            t!("Gravar", "Record")
        };
        let toggle = Switch::new(recording)
            .label(name)
            .on_toggle(|s: &mut GtApp| s.set_pref(|p| p.record_history = !p.record_history))
            .build(k)
            .key("record-history")
            .help(t!(
                "Guardar novas operações neste computador.",
                "Save new operations on this computer."
            ));
        let refresh = tool(
            &icon::ARROWS_CLOCKWISE,
            t!("Atualizar (F5)", "Refresh (F5)"),
        )
        .on_press(|s: &mut GtApp| s.history_view.invalidate())
        .build(k)
        .key("history-refresh");
        let last = view.list.as_ref().map_or(0, |page| page.high_id);
        let clear = tool(
            &icons::BROOM,
            t!("Limpar todo o histórico…", "Clear all history…"),
        )
        .disabled(last == 0 || view.deleting)
        .on_press(move |s: &mut GtApp| s.modal = Some(Modal::EraseHistory(Erase::Through(last))))
        .build(k)
        .key("history-clear");
        bar = bar.child(toggle).child(refresh);
        if view.selected.is_none() {
            bar = bar.child(clear);
        }
        bar
    }

    pub(super) fn history_content(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> El {
        let view = &self.history_view;
        if self.ctrl.history.is_none() {
            return text(t!("Histórico indisponível.", "History unavailable."))
                .color(k.c.danger.fg);
        }
        let mut body = col().w_full().grow(1.0).min_h(0.0).gap(10.0);
        if let Some(error) = &view.save_error {
            body = body.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(tf!("Falha ao salvar. {error}", "Save failed. {error}"))
                            .role("alert")
                            .color(k.c.danger.fg)
                            .wrap_anywhere()
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        tool(&icon::X, t!("Dispensar aviso", "Dismiss warning"))
                            .on_press(|s: &mut GtApp| s.history_view.save_error = None)
                            .build(k)
                            .key("history-dismiss-warning"),
                    ),
            );
        }
        if let Some(op) = &view.selected {
            body = body
                .child(view.detail_header(k, op, width))
                .child(view.search_box(k, width).w_full());
        } else {
            body = body.child(view.search_bar(k, width));
        }
        let mut scroll = col()
            .key("history-scroll")
            .gap(10.0)
            .px(16.0)
            .pt(4.0)
            .pb(16.0);
        if view.selected.is_none() && view.expanded {
            scroll = scroll.child(view.filters(k, width, layer));
        }
        if let Some(error) = &view.error {
            scroll = scroll.child(
                text(error.as_str())
                    .role("alert")
                    .color(k.c.danger.fg)
                    .wrap_anywhere(),
            );
        } else if let Some(op) = &view.selected {
            scroll = scroll.child(view.details(k, op));
        } else {
            scroll = scroll.child(view.results(k, width, self.ctrl.state.settings.record_history));
        }
        body.child(
            scroll
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
                .mx(-16.0)
                .mt(-4.0)
                .grow(1.0)
                .min_h(0.0),
        )
        .children(view.pager(k))
    }
}
