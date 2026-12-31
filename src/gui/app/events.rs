//! Resultados das threads de trabalho aplicados à interface.
use std::path::PathBuf;

use kit_rune::prelude::{Notice, Tx};

use super::{GtApp, ToastKind};
use crate::app::state::OperationKind;
use crate::core::models::format_integer;
use crate::gui::modals::Modal;
use crate::gui::pages::Page;

impl GtApp {
    /// Mostra o painel de operações por causa de uma operação que começou. Se ele estava
    /// fechado, fecha sozinho quando as operações terminarem sem erro.
    pub fn show_ops_panel(&mut self) {
        if !self.ops_open {
            self.ops_open = true;
            self.ops_auto_close = Some(self.failed_operations().collect());
        }
    }

    fn failed_operations(&self) -> impl Iterator<Item = u64> + '_ {
        self.ctrl
            .state
            .operations
            .iter()
            .filter(|t| t.error_count > 0)
            .map(|t| t.id)
    }

    /// Fecha o painel aberto por `show_ops_panel` quando não há mais operação em andamento.
    /// Se alguma terminou com erro, o painel fica aberto para o erro ser visto.
    fn auto_close_ops_panel(&mut self) {
        if self.ops_auto_close.is_none() || self.ctrl.state.has_running_operations() {
            return;
        }
        let before = self.ops_auto_close.take().unwrap();
        if self.failed_operations().all(|id| before.contains(&id)) {
            self.ops_open = false;
        }
    }

    /// Aplica o que chegou das threads de trabalho desde o quadro anterior.
    pub(super) fn pump_events(&mut self, tx: &mut Tx) -> bool {
        let copied = self.poll_path_text(tx);
        let pasted = self.modal.is_none() && self.poll_paste();
        let (count, out) = self.ctrl.poll_events();
        self.auto_close_ops_panel();
        for (id, children) in out.tree_children_loaded {
            self.on_tree_children(id, children);
        }
        if out.directory_loaded {
            self.on_directory_loaded();
        }
        if out.search_finished {
            self.on_search_finished();
        }
        let submitted = if out.directory_loaded {
            self.submitted_address
                .take()
                .filter(|(v, _)| *v == self.ctrl.state.load_version)
        } else {
            None
        };
        if let Some(msg) = out.load_failed {
            self.on_load_failed(msg, submitted.map(|(_, text)| text), tx);
        } else if out.directory_loaded && !out.search_finished {
            // Um erro persistente oculto pelo diálogo não deve reaparecer depois
            // que a mesma pasta voltou a abrir. A volta à pasta anterior não o resolve.
            let path = &self.ctrl.state.active_tab().current_path;
            self.ui.set_notice(&format!("folder:{path:?}"), None, tx);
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
            self.finish_tree_operation(id);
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
        let edited = self.poll_edit();
        self.conflicts.extend(out.conflicts);
        if self.ctrl.state.close_after_cancel || self.close_after_edit {
            self.conflicts.clear();
        } else if self.modal.is_none()
            && let Some(request) = self.conflicts.pop_front()
        {
            self.modal = Some(Modal::CopyConflict(request));
        }
        count > 0 || edited || pasted || copied
    }

    fn on_directory_loaded(&mut self) {
        self.clear_selection_cache();
        self.refresh_tree_node();
        // A lista mudou: índices antigos deixam de valer. Re-seleciona por caminho quando pedido.
        self.selected.clear();
        self.rename = None;
        let paths = std::mem::take(&mut self.reselect);
        if !paths.is_empty() {
            let items = &self.ctrl.state.all_items;
            if let [only] = paths.as_slice() {
                // Voltar à pasta anterior, mostrar na pasta ou renomear um arquivo.
                if let Some(i) = items.iter().position(|it| it.full_path == *only) {
                    self.selected.insert(i);
                }
            } else {
                // Na recarga da mesma pasta os caminhos vêm da própria listagem.
                // Compare os bytes originais sem decompor cada caminho em componentes.
                let wanted: std::collections::HashSet<_> =
                    paths.into_iter().map(PathBuf::into_os_string).collect();
                self.selected = items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, it)| wanted.contains(it.full_path.as_os_str()).then_some(i))
                    .collect();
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
        let on_results = self.page == Page::Search;
        // F5 e a troca de aba também repetem a pesquisa. Mantém a página escolhida.
        if let Some(res) = &self.ctrl.state.last_search_result {
            if res.truncated || res.cancelled || res.errors > 0 {
                self.toast(self.ctrl.state.status.clone(), ToastKind::Info);
            } else if !on_results {
                // Em Resultados o mesmo resumo já está no status acessível. A
                // notificação animada cobriria as últimas linhas por vários segundos.
                let msg = tf!(
                    "Pesquisa concluída: {} resultado(s) em {}",
                    "Search completed: {} result(s) in {}",
                    format_integer(self.ctrl.state.all_items.len() as u64),
                    crate::core::models::format_elapsed_precise(res.elapsed)
                );
                self.toast(msg, ToastKind::Success);
            }
        }
    }

    /// Pasta sem permissão/removida: avisa e volta para onde estava (não fica "preso" nela).
    /// `submitted`: endereço digitado que levou à falha, devolvido ao campo para correção.
    fn on_load_failed(&mut self, msg: String, submitted: Option<String>, tx: &mut Tx) {
        let failed = self.ctrl.state.active_tab().current_path.clone();
        if self.ctrl.state.active_tab().active_search_request.is_some() {
            self.toast(msg, ToastKind::Error);
        } else {
            let notice = if self.ctrl.revert_failed_navigation() {
                self.after_navigation();
                self.reselect_after_nav(failed.clone());
                Notice::error(format!(
                    "{} — {}",
                    crate::core::models::folder_display_name(&failed),
                    msg
                ))
            } else {
                Notice::error(msg)
            };
            self.ui
                .set_notice(&format!("folder:{failed:?}"), Some(notice), tx);
        }
        if let Some(text) = submitted {
            self.show_address_editor(&text);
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
            let kind = if task.error_count > 0 {
                ToastKind::Warning
            } else if task.cancelled {
                ToastKind::Info
            } else {
                ToastKind::Success
            };
            let label = if task.error_count > 0 || task.kind == OperationKind::Permissions {
                task.status_text.as_str()
            } else if task.cancelled {
                t!("cancelada", "canceled")
            } else {
                t!("concluída", "completed")
            };
            self.toast(format!("{} — {label}", task.summary), kind);
        }
    }
}
