//! Resultados das threads de trabalho aplicados à interface.
use eframe::egui;
use std::path::PathBuf;

use super::{GtApp, ToastKind};
use crate::core::models::format_integer;
use crate::gui::modals::Modal;
use crate::gui::pages::Page;

impl GtApp {
    /// Mostra o painel de operações por causa de uma operação que começou. Se ele estava
    /// fechado, fecha sozinho quando as operações terminarem sem erro.
    pub fn show_ops_panel(&mut self) {
        if !self.ops_open {
            self.ops_open = true;
            self.ops_auto_close = Some(self.failed_operation_count());
        }
    }

    fn failed_operation_count(&self) -> usize {
        self.ctrl
            .state
            .operations
            .iter()
            .filter(|t| t.error_count > 0)
            .count()
    }

    /// Fecha o painel aberto por `show_ops_panel` quando não há mais operação em andamento.
    /// Se alguma terminou com erro, o painel fica aberto para o erro ser visto.
    fn auto_close_ops_panel(&mut self) {
        let Some(failed_before) = self.ops_auto_close else {
            return;
        };
        if self.ctrl.state.has_running_operations() {
            return;
        }
        self.ops_auto_close = None;
        if self.failed_operation_count() <= failed_before {
            self.ops_open = false;
        }
    }

    /// Aplica o que chegou das threads de trabalho desde o quadro anterior.
    pub(super) fn pump_events(&mut self, ctx: &egui::Context) {
        if self.modal.is_none() {
            self.poll_paste();
        }
        let (_, out) = self.ctrl.poll_events();
        self.auto_close_ops_panel();
        if out.directory_loaded {
            self.on_directory_loaded();
        }
        if out.search_finished {
            self.on_search_finished();
        }
        for (id, children) in out.tree_children_loaded {
            self.on_tree_children(id, children);
        }
        let submitted = if out.directory_loaded {
            self.submitted_address
                .take()
                .filter(|(v, _)| *v == self.ctrl.state.load_version)
        } else {
            None
        };
        if let Some(msg) = out.load_failed {
            self.on_load_failed(msg, submitted.map(|(_, text)| text));
        }
        if out.hotplug_refreshed {
            self.toast(
                t!("Unidades atualizadas", "Drives refreshed"),
                ToastKind::Info,
            );
        }
        if let Some((msg, is_err)) = out.toast_notice {
            self.toast(
                msg,
                if is_err {
                    ToastKind::Error
                } else {
                    ToastKind::Success
                },
            );
        }
        if let Some((title, body)) = out.dialog_error {
            self.on_background_error(title, body);
        }
        for change in out.transfers {
            self.undo.record_transfer(change);
        }
        for id in out.operations_finished {
            self.announce_finished(id);
        }
        if out.reload_directory
            && !self.ctrl.state.is_searching
            && self.ctrl.state.active_tab().active_search_request.is_none()
        {
            self.reload_keep_selection();
        }
        if let Some(path) = out.navigate_to {
            self.navigate(path);
        }
        self.poll_edit();
        self.conflicts.extend(out.conflicts);
        if self.ctrl.state.close_after_cancel || self.close_after_edit {
            self.conflicts.clear();
        } else if self.modal.is_none()
            && let Some(request) = self.conflicts.pop_front()
        {
            self.modal = Some(Modal::CopyConflict(request));
        }
        self.close_when_idle(ctx, out.should_close_window);
    }

    /// Fecha a janela quando termina a última tarefa que segurava o fechamento.
    fn close_when_idle(&mut self, ctx: &egui::Context, requested: bool) {
        if self.close_after_edit && !self.undo.busy() {
            self.close_after_edit = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if (requested || self.ctrl.state.close_after_cancel)
            && !self.ctrl.state.has_running_operations()
            && !self.drive.busy()
            && !self.undo.busy()
        {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_directory_loaded(&mut self) {
        self.clear_selection_cache();
        self.cargo_dir_cache = None;
        // A árvore reflete pastas novas/removidas da pasta recarregada; a lista antiga fica até a nova chegar.
        let cur = self.ctrl.state.active_tab().current_path.clone();
        if self.tree_children.contains_key(&cur) {
            self.tree_refresh(&cur);
        }
        // A lista mudou: índices antigos deixam de valer. Re-seleciona por caminho quando pedido.
        self.selected.clear();
        self.rename = None;
        if !self.reselect.is_empty() {
            let wanted: std::collections::HashSet<PathBuf> =
                std::mem::take(&mut self.reselect).into_iter().collect();
            for (i, it) in self.ctrl.state.all_items.iter().enumerate() {
                if wanted.contains(&it.full_path) {
                    self.selected.insert(i);
                }
            }
            if let Some(&first) = self.selected.iter().next()
                && let Some(row) = self.ctrl.state.visible.iter().position(|&v| v == first)
            {
                self.cursor_row = Some(row);
                self.anchor_row = Some(row);
                self.scroll_to_row = Some(row);
            }
        }
        let n = self.ctrl.state.visible.len();
        if self.cursor_row.is_some_and(|r| r >= n) {
            self.cursor_row = None;
            self.anchor_row = None;
        }
    }

    fn on_search_finished(&mut self) {
        self.page = Page::Search;
        if let Some(res) = &self.ctrl.state.last_search_result {
            let found = self.ctrl.state.all_items.len();
            let msg = tf!(
                "Pesquisa concluída: {} resultado(s) em {}",
                "Search completed: {} result(s) in {}",
                format_integer(found as u64),
                crate::core::models::format_elapsed_precise(res.elapsed)
            );
            if res.truncated || res.cancelled || res.errors > 0 {
                self.toast(self.ctrl.state.status.clone(), ToastKind::Info);
            } else {
                self.toast(msg, ToastKind::Success);
            }
        }
    }

    fn on_tree_children(&mut self, id: u64, children: Vec<(String, PathBuf)>) {
        if let Some(path) = self.tree_pending.remove(&id) {
            // Limite de memória: árvores enormes guardam no máximo 4.000 nós lidos.
            if self.tree_children.len() > 4_000 {
                self.tree_children
                    .retain(|k, _| self.tree_expanded.contains(k));
            }
            self.tree_children
                .insert(path, std::sync::Arc::new(children));
        }
    }

    /// Pasta sem permissão/removida: avisa e volta para onde estava (não fica "preso" nela).
    /// `submitted`: endereço digitado que levou à falha, devolvido ao campo para correção.
    fn on_load_failed(&mut self, msg: String, submitted: Option<String>) {
        let failed = self.ctrl.state.active_tab().current_path.clone();
        if self.ctrl.state.active_tab().active_search_request.is_none()
            && self.ctrl.revert_failed_navigation()
        {
            self.after_navigation();
            self.reselect_after_nav(failed.clone());
            self.toast(
                format!(
                    "{} — {}",
                    crate::core::models::folder_display_name(&failed),
                    msg
                ),
                ToastKind::Error,
            );
        } else {
            self.toast(msg, ToastKind::Error);
        }
        if let Some(text) = submitted {
            self.address_edit = Some(text);
            self.focus_address = true;
        }
    }

    fn on_background_error(&mut self, title: String, body: String) {
        // Um diálogo aberto (conflito de cópia, exclusão, nome digitado) não pode sumir por
        // causa de um erro que chegou em segundo plano: o conflito descartado nunca seria copiado.
        if self.modal.is_some() {
            self.toast(format!("{title} — {body}"), ToastKind::Error);
        } else {
            self.modal = Some(Modal::Message {
                title,
                body,
                error: true,
            });
        }
    }

    fn announce_finished(&mut self, id: u64) {
        if let Some(task) = self.ctrl.state.operations.iter().find(|t| t.id == id) {
            let (kind, text) = if task.error_count > 0 {
                (
                    ToastKind::Warning,
                    format!("{} — {}", task.summary, task.status_text),
                )
            } else if task.cancelled {
                (
                    ToastKind::Info,
                    tf!("{} — cancelada", "{} — canceled", task.summary),
                )
            } else {
                (
                    ToastKind::Success,
                    tf!("{} — concluída", "{} — completed", task.summary),
                )
            };
            self.toast(text, kind);
        }
    }
}
