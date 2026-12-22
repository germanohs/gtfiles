use super::ExplorerController;
use crate::app::state::{
    OperationKind, OperationTask, TransferChange, TransferConflict, TreeNodeData, UiEvent,
};
use crate::core::models::{format_elapsed_precise, format_integer};
use crate::core::operation_progress::OperationPhase;
use jiff::Timestamp;
use std::path::PathBuf;

/// Result of applying background `UiEvent`s onto `ExplorerController`.
#[derive(Debug, Default)]
pub struct EventOutcome {
    pub dialog_error: Option<(String, String)>,
    pub should_close_window: bool,
    pub reload_directory: bool,
    pub refresh_sidebar: bool,
    pub navigate_to: Option<PathBuf>,
    pub tree_children_loaded: Vec<(u64, Vec<TreeNodeData>, Option<String>)>,
    pub directory_loaded: bool,
    /// A pasta pedida não pôde ser lida (permissão, removida…): mensagem para a interface.
    pub load_failed: Option<String>,
    pub search_finished: bool,
    pub operations_finished: Vec<u64>,
    pub transfers: Vec<TransferChange>,
    pub conflicts: Vec<TransferConflict>,
    pub hotplug_refreshed: bool,
    pub toast_notice: Option<(String, bool)>,
}

impl ExplorerController {
    /// Drains all pending worker events, updating `self.state` and returning aggregated UI hints.
    pub fn poll_events(&mut self) -> (usize, EventOutcome) {
        let mut count = 0usize;
        let mut outcome = EventOutcome::default();
        while let Ok(ev) = self.rx.try_recv() {
            count += 1;
            self.apply_event(ev, &mut outcome);
        }
        if !outcome.operations_finished.is_empty()
            && self.state.close_after_cancel
            && !self.state.has_running_operations()
        {
            outcome.should_close_window = true;
            outcome.reload_directory = false;
        }
        (count, outcome)
    }

    fn finish_operation(
        &mut self,
        id: u64,
        out: &mut EventOutcome,
        refresh: bool,
    ) -> Option<&mut OperationTask> {
        out.operations_finished.push(id);
        out.reload_directory |= refresh;
        let task = self.state.operation_mut(id)?;
        task.is_running = false;
        task.cancel = None;
        task.finished_at = Some(Timestamp::now());
        Some(task)
    }

    fn finish_external(
        &mut self,
        id: u64,
        status: String,
        error: Option<(String, String)>,
        refresh: bool,
        out: &mut EventOutcome,
    ) {
        if let Some(task) = self.finish_operation(id, out, refresh) {
            task.status_text.clone_from(&status);
            if let Some((_, message)) = &error {
                task.error_count = 1;
                task.error_samples.push(message.clone());
            } else if matches!(
                task.kind,
                OperationKind::ArchiveCompress | OperationKind::ArchiveExtract
            ) {
                task.simple_percent = Some(100);
            }
        }
        if error.is_some() {
            out.dialog_error = error;
        }
        self.state.status = status;
    }

    fn finish_load_timing(&mut self) {
        self.state.last_load_elapsed = self.state.load_started.take().map(|t| t.elapsed());
    }

    fn apply_event(&mut self, ev: UiEvent, out: &mut EventOutcome) {
        match ev {
            UiEvent::DirectoryPreview { version, items } => {
                if self.state.load_version == version && self.state.is_loading {
                    self.state.all_items = items.into();
                    self.state.recompute_visible();
                }
            }
            UiEvent::DirectoryLoaded {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                watch,
                version,
                prepared,
                items,
                status,
            } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.pending_nav = None;
                // Só descarte entradas antigas depois que a navegação puder ser confirmada.
                let history = &mut self.state.active_tab_mut().back_stack;
                if history.len() > 256 {
                    history.drain(..64);
                }
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    self.watch = watch;
                }
                self.state.all_items = items.into();
                let (visible, order, filter) = prepared;
                self.state.apply_visible(visible, order, Some(&filter));
                self.finish_load_timing();
                self.state.status = status;
                out.directory_loaded = true;
            }
            UiEvent::DirectoryLoadFailed { version, message } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.finish_load_timing();
                self.state.all_items = Default::default();
                self.state.visible = Default::default();
                self.state.update_counts();
                self.state.status = message.clone();
                out.directory_loaded = true;
                out.load_failed = Some(message);
            }
            UiEvent::AdvancedSearchProgress {
                version,
                progress,
                literal,
            } => {
                if version != self.state.load_version || !self.state.is_searching {
                    return;
                }
                let lines_part = if literal || progress.matching_lines > 0 {
                    tf!(
                        " · {} linhas",
                        " · {} lines",
                        format_integer(progress.matching_lines)
                    )
                } else {
                    String::new()
                };
                self.state.status = tf!(
                    "Pesquisando… {} examinados · {} encontrados{lines_part} · {}",
                    "Searching… {} examined · {} found{lines_part} · {}",
                    format_integer(progress.examined_files),
                    format_integer(progress.found_files as u64),
                    format_elapsed_precise(progress.elapsed)
                );
                self.state.search_progress = Some(progress);
            }
            UiEvent::AdvancedSearchFinished {
                result_rows,
                version,
                result,
                items,
                visible,
                order,
                literal,
            } => {
                if version != self.state.load_version {
                    return;
                }
                self.state.is_loading = false;
                self.state.is_searching = false;
                self.finish_load_timing();
                let lines_part = if literal || result.matching_lines > 0 {
                    tf!(
                        " · {} linhas",
                        " · {} lines",
                        format_integer(result.matching_lines)
                    )
                } else {
                    String::new()
                };
                let headline = if result.truncated {
                    t!(
                        "Limite de resultados atingido (parcial)",
                        "Result limit reached (partial)"
                    )
                } else if result.cancelled {
                    t!("Busca cancelada (parcial)", "Search canceled (partial)")
                } else {
                    t!("Busca concluída", "Search completed")
                };
                self.state.status = tf!(
                    "{headline}: {} encontrados em {} examinados{lines_part} · Tempo: {}",
                    "{headline}: {} found in {} examined{lines_part} · Time: {}",
                    format_integer(items.len() as u64),
                    format_integer(result.examined_files),
                    format_elapsed_precise(result.elapsed)
                );
                self.state.all_items = items.into();
                if result.errors > 0 {
                    self.state
                        .status
                        .push_str(&tf!(" · {} erros", " · {} errors", result.errors));
                }
                self.state.result_rows = result_rows;
                self.state.last_search_result = Some(result);
                self.state.apply_visible(visible, order, None);
                out.search_finished = true;
                out.directory_loaded = true;
            }
            UiEvent::OperationProgress { version, progress } => {
                if let Some(task) = self.state.operation_mut(version) {
                    task.progress = Some(progress);
                }
            }
            UiEvent::TransferBlocked { id, reason } => {
                // A verificação não iniciou uma cópia. Não deixe uma tarefa fantasma
                // nem mostre um aviso de sucesso por uma ação ainda não confirmada.
                let Some(index) = self.state.operations.iter().position(|t| t.id == id) else {
                    return;
                };
                let task = self.state.operations.remove(index);
                if task.is_cancelling() || self.state.close_after_cancel {
                    self.state.status = t!("Operação cancelada.", "Operation canceled.").into();
                    return;
                }
                match reason {
                    Ok(conflict) => {
                        self.state.status =
                            t!("Há itens com o mesmo nome.", "Some names already exist.").into();
                        out.conflicts.push(conflict);
                    }
                    Err(error) => {
                        self.state.status.clone_from(&error);
                        out.toast_notice = Some((error, true));
                    }
                }
            }
            UiEvent::OperationFinished {
                version,
                result,
                change,
            } => {
                if let Some(change) = change {
                    out.transfers.push(change);
                }
                if let Some(task) = self.finish_operation(version, out, true) {
                    task.error_count =
                        result.final_progress.errors.max(result.errors.len() as u64) as usize;
                    task.error_samples = result.errors.into_iter().take(200).collect();
                    task.status_text = match result.final_progress.phase {
                        OperationPhase::Cancelled => t!("Cancelada", "Canceled").to_string(),
                        _ if task.error_count > 0 => {
                            tf!(
                                "Concluída com {} erro(s)",
                                "Completed with {} error(s)",
                                format_integer(task.error_count as u64)
                            )
                        }
                        _ => t!("Concluída", "Completed").to_string(),
                    };
                    let status = match result.final_progress.phase {
                        OperationPhase::Cancelled => {
                            t!("Operação cancelada.", "Operation canceled.").to_string()
                        }
                        _ if task.error_count > 0 => tf!(
                            "Concluído com {} erro(s) ({} arquivos).",
                            "Completed with {} error(s) ({} files).",
                            format_integer(task.error_count as u64),
                            format_integer(result.final_progress.completed_files)
                        ),
                        _ => tf!(
                            "Operação concluída: {} arquivos · {} em {}.",
                            "Operation completed: {} files · {} in {}.",
                            format_integer(result.final_progress.completed_files),
                            crate::core::models::format_size(result.final_progress.completed_bytes),
                            format_elapsed_precise(result.final_progress.elapsed)
                        ),
                    };
                    task.progress = Some(result.final_progress);
                    self.state.status = status;
                }
            }
            UiEvent::ArchiveProgress { id, percent, label } => {
                if let Some(task) = self.state.operation_mut(id) {
                    task.simple_percent = Some(percent);
                    task.status_text = label.clone();
                }
                self.state.status = label;
            }
            UiEvent::ArchiveFinished {
                id,
                status,
                dialog_error,
            } => {
                let error = dialog_error.map(|err| ("7-Zip".to_owned(), err));
                let refresh = error.is_none();
                self.finish_external(id, status, error, refresh, out);
            }
            UiEvent::TreeChildrenLoaded {
                node_id,
                children,
                error,
            } => {
                out.tree_children_loaded.push((node_id, children, error));
            }
            UiEvent::VolumeMounted { label, mount_point } => {
                self.state.status = tf!(
                    "{label} montado em {}",
                    "{label} mounted at {}",
                    mount_point.display()
                );
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
                out.navigate_to = Some(mount_point);
            }
            UiEvent::VolumeMountFailed { label, message } => {
                self.state.status = tf!(
                    "Não foi possível montar {label}.",
                    "Could not mount {label}."
                );
                out.dialog_error = Some((tf!("Montar {label}", "Mount {label}"), message));
            }
            UiEvent::VolumeUnmounted { label, ejected } => {
                self.state.status = if ejected {
                    tf!("{label} ejetado com segurança.", "{label} safely ejected.")
                } else {
                    tf!("{label} desmontado.", "{label} unmounted.")
                };
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
            }
            UiEvent::VolumeUnmountFailed { label, message } => {
                self.state.status = tf!(
                    "Falha ao desconectar {label}.",
                    "Failed to disconnect {label}."
                );
                out.dialog_error = Some((tf!("Unidade {label}", "Drive {label}"), message));
            }
            UiEvent::NetworkConnected { label, mount_point } => {
                self.state.status = tf!("Conectado a {label}", "Connected to {label}");
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
                out.navigate_to = Some(mount_point);
            }
            UiEvent::NetworkConnectFailed { label, message } => {
                self.state.status = tf!(
                    "Falha ao conectar em {label}.",
                    "Failed to connect to {label}."
                );
                out.dialog_error =
                    Some((tf!("Conectar em {label}", "Connect to {label}"), message));
            }
            UiEvent::NetworkDisconnected { label } => {
                self.state.status = tf!("{label} desconectado.", "{label} disconnected.");
                self.refresh_sidebar_data();
                out.refresh_sidebar = true;
            }
            UiEvent::NetworkDisconnectFailed { label, message } => {
                self.state.status = tf!(
                    "Falha ao desconectar {label}.",
                    "Failed to disconnect {label}."
                );
                out.dialog_error =
                    Some((tf!("Desconectar {label}", "Disconnect {label}"), message));
            }
            UiEvent::SidebarRefreshed {
                sig,
                storage_volumes,
                mounted_network_shares,
                notify_hotplug,
            } => {
                self.state.last_storage_signature = sig;
                self.state.storage_volumes = storage_volumes;
                self.state.mounted_network_shares = mounted_network_shares;
                out.refresh_sidebar = true;
                out.hotplug_refreshed |= notify_hotplug;
                self.finish_sidebar_refresh();
            }
            UiEvent::SidebarUnchanged => self.finish_sidebar_refresh(),
            UiEvent::SettingsSaved(result) => self.state.settings_saved(result),
            UiEvent::DirectoryTreeExported {
                status,
                dialog_error,
            } => {
                self.state.status = status;
                if let Some(err) = dialog_error {
                    out.dialog_error = Some((
                        t!("Exportar lista de pastas", "Export folder list").to_string(),
                        err,
                    ));
                }
            }
            UiEvent::SearchResultsExported { status, error } => {
                self.state.status = status.clone();
                out.toast_notice = Some((status, error.is_some()));
            }
            UiEvent::RootOperationFinished {
                id,
                status,
                dialog_error,
                refresh,
            } => {
                let error = dialog_error.map(|err| {
                    (
                        tf!(
                            "Operação como {}",
                            "Operation as {}",
                            crate::platform::elevation::elevation_label()
                        ),
                        err,
                    )
                });
                self.finish_external(id, status, error, refresh, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::network_models::{MountedNetworkShare, NetworkUnmountKind};

    #[test]
    fn explicit_sidebar_refresh_can_clear_empty_results_and_replay_a_request() {
        let mut ctrl = ExplorerController::new();
        ctrl.state.mounted_network_shares.push(MountedNetworkShare {
            display_name: "old".into(),
            mount_point: "/mnt/share".into(),
            source: String::new(),
            protocol_label: "SMB".into(),
            unmount_kind: NetworkUnmountKind::SessionManaged,
        });
        let mut outcome = EventOutcome::default();
        ctrl.refresh_sidebar_data();
        assert!(ctrl.sidebar_pending);
        ctrl.apply_event(UiEvent::SidebarUnchanged, &mut outcome);
        assert!(ctrl.sidebar_refreshing);
        assert!(!ctrl.sidebar_pending);
        assert_eq!(ctrl.state.mounted_network_shares.len(), 1);
        ctrl.apply_event(
            UiEvent::SidebarRefreshed {
                sig: ctrl.state.last_storage_signature,
                storage_volumes: vec![],
                mounted_network_shares: vec![],
                notify_hotplug: false,
            },
            &mut outcome,
        );
        assert!(!ctrl.sidebar_refreshing);
        assert!(ctrl.state.mounted_network_shares.is_empty());
        assert!(outcome.refresh_sidebar);
    }
}
