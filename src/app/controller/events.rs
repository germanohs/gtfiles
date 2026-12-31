//! O que cada mensagem das threads de trabalho muda no estado e o que a interface deve fazer.
mod listing;
mod operations;

use std::path::PathBuf;

use self::listing::progress_status;
use super::ExplorerController;
use crate::app::state::{TransferChange, TransferConflict, UiEvent};

/// Result of applying background `UiEvent`s onto `ExplorerController`.
#[derive(Debug, Default)]
pub struct EventOutcome {
    pub dialog_error: Option<(String, String)>,
    pub should_close_window: bool,
    pub reload_directory: bool,
    pub refresh_sidebar: bool,
    pub navigate_to: Option<PathBuf>,
    /// Nó da árvore com o nome e o caminho de cada subpasta.
    pub tree_children_loaded: Vec<(u64, Vec<(String, PathBuf)>)>,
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
    /// Drains all pending worker events, updating `self.state` and returning aggregated UI hints
    /// and how many of the events may have changed something on screen.
    pub fn poll_events(&mut self) -> (usize, EventOutcome) {
        let mut count = 0usize;
        let mut outcome = EventOutcome::default();
        while let Ok(ev) = self.rx.try_recv() {
            count += usize::from(self.apply_event(ev, &mut outcome));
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

    /// Devolve se a mensagem pode ter alterado a tela.
    fn apply_event(&mut self, ev: UiEvent, out: &mut EventOutcome) -> bool {
        match ev {
            UiEvent::DirectoryPreview { version, items } => {
                if self.state.load_version == version && self.state.is_loading {
                    self.state.all_items = items.into();
                    self.state.recompute_visible();
                }
            }
            // Resposta a uma listagem ou pesquisa que já foi trocada por outra.
            UiEvent::DirectoryLoaded { version, .. }
            | UiEvent::DirectoryLoadFailed { version, .. }
            | UiEvent::AdvancedSearchProgress { version, .. }
                if version != self.state.load_version => {}
            UiEvent::AdvancedSearchFinished {
                version,
                result_rows,
                items,
                ..
            } if version != self.state.load_version => {
                super::listing::release_results(&result_rows, items);
            }
            UiEvent::DirectoryLoaded {
                watch,
                prepared,
                items,
                status,
                ..
            } => {
                {
                    self.watch = watch;
                }
                self.directory_loaded(prepared, items, status, out);
            }
            UiEvent::DirectoryLoadFailed { message, .. } => {
                self.directory_load_failed(message, out);
            }
            UiEvent::AdvancedSearchProgress {
                progress, literal, ..
            } => {
                if self.state.is_searching {
                    self.state.status = progress_status(&progress, literal);
                    self.state.search_progress = Some(progress);
                }
            }
            UiEvent::AdvancedSearchFinished {
                result_rows,
                result,
                items,
                visible,
                order,
                literal,
                ..
            } => self.search_finished((visible, order), items, result_rows, result, literal, out),
            UiEvent::OperationProgress { version, progress } => {
                let mut status_update = None;
                if let Some(task) = self.state.operation_mut(version) {
                    if task.is_running && !task.is_cancelling() {
                        let line = operations::running_status(task.kind, &progress);
                        if !line.is_empty() {
                            status_update = Some(line);
                        }
                    }
                    task.progress = Some(progress);
                }
                if let Some(line) = status_update {
                    self.state.status = line;
                }
            }
            UiEvent::TransferBlocked { id, reason } => self.transfer_blocked(id, reason, out),
            UiEvent::OperationFinished {
                version,
                result,
                change,
            } => self.operation_finished(version, result, change, out),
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
                cancelled,
                dialog_error,
            } => {
                if let Some(task) = self.state.operation_mut(id) {
                    task.cancelled = cancelled;
                }
                let error = dialog_error.map(|err| ("7-Zip".to_owned(), err));
                let refresh = error.is_none();
                self.finish_external(id, status, error, refresh, out);
            }
            UiEvent::TreeChildrenLoaded { node_id, children } => {
                out.tree_children_loaded.push((node_id, children));
            }
            UiEvent::VolumeMounted { label, mount_point } => {
                let status = tf!(
                    "{label} montado em {}",
                    "{label} mounted at {}",
                    mount_point.display()
                );
                self.places_changed(status, out);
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
                let status = if ejected {
                    tf!("{label} ejetado com segurança.", "{label} safely ejected.")
                } else {
                    tf!("{label} desmontado.", "{label} unmounted.")
                };
                self.places_changed(status, out);
            }
            UiEvent::VolumeUnmountFailed { label, message } => {
                self.state.status = tf!(
                    "Falha ao desconectar {label}.",
                    "Failed to disconnect {label}."
                );
                out.dialog_error = Some((tf!("Unidade {label}", "Drive {label}"), message));
            }
            UiEvent::NetworkConnected { label, mount_point } => {
                let status = tf!("Conectado a {label}", "Connected to {label}");
                self.places_changed(status, out);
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
                let status = tf!("{label} desconectado.", "{label} disconnected.");
                self.places_changed(status, out);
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
                // Uma montagem interna (por exemplo a do portal de documentos)
                // muda /proc/mounts sem alterar nenhuma unidade exibida.
                if notify_hotplug
                    && self.state.storage_volumes == storage_volumes
                    && self.state.mounted_network_shares == mounted_network_shares
                {
                    self.finish_sidebar_refresh();
                    return false;
                }
                self.state.storage_volumes = storage_volumes;
                self.state.mounted_network_shares = mounted_network_shares;
                out.refresh_sidebar = true;
                out.hotplug_refreshed |= notify_hotplug;
                self.finish_sidebar_refresh();
            }
            UiEvent::SidebarUnchanged => {
                self.finish_sidebar_refresh();
                return false;
            }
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
        true
    }

    /// Uma unidade ou pasta de rede entrou ou saiu.
    fn places_changed(&mut self, status: String, out: &mut EventOutcome) {
        self.state.status = status;
        self.refresh_sidebar_data();
        out.refresh_sidebar = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::OperationKind;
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

    #[test]
    fn a_sidebar_check_without_news_is_not_a_change() {
        let mut ctrl = ExplorerController::new();
        let (tx, rx) = std::sync::mpsc::channel();
        ctrl.rx = rx;
        tx.send(UiEvent::SidebarUnchanged).unwrap();
        assert_eq!(ctrl.poll_events().0, 0);
        tx.send(UiEvent::VolumeUnmounted {
            label: String::new(),
            ejected: false,
        })
        .unwrap();
        assert_eq!(ctrl.poll_events().0, 1);
    }

    #[test]
    fn only_a_visible_hotplug_change_redraws_and_notifies() {
        let mut ctrl = ExplorerController::new();
        let (tx, rx) = std::sync::mpsc::channel();
        ctrl.rx = rx;
        let share = MountedNetworkShare {
            display_name: "projetos".into(),
            mount_point: "/mnt/projetos".into(),
            source: String::new(),
            protocol_label: "SMB".into(),
            unmount_kind: NetworkUnmountKind::SessionManaged,
        };
        for (sig, shares, changed) in [
            (1, vec![], false),
            (2, vec![share.clone()], true),
            (3, vec![share], false),
            (4, vec![], true),
        ] {
            ctrl.sidebar_refreshing = true;
            tx.send(UiEvent::SidebarRefreshed {
                sig,
                storage_volumes: vec![],
                mounted_network_shares: shares,
                notify_hotplug: true,
            })
            .unwrap();
            let (count, out) = ctrl.poll_events();
            assert_eq!(count, usize::from(changed));
            assert_eq!(out.refresh_sidebar, changed);
            assert_eq!(out.hotplug_refreshed, changed);
            assert_eq!(ctrl.state.last_storage_signature, sig);
            assert!(!ctrl.sidebar_refreshing);
        }
    }

    #[test]
    fn cancelled_archive_is_not_reported_as_completed() {
        let mut ctrl = ExplorerController::new();
        for cancelled in [true, false] {
            let id = ctrl
                .push_task(
                    OperationKind::ArchiveCompress,
                    String::new(),
                    None,
                    |_, _, _| UiEvent::SidebarUnchanged,
                )
                .unwrap()
                .0;
            ctrl.state.operation_mut(id).unwrap().simple_percent = Some(37);
            let event = UiEvent::ArchiveFinished {
                id,
                status: "Operação 7-Zip cancelada.".into(),
                cancelled,
                dialog_error: None,
            };
            ctrl.apply_event(event, &mut EventOutcome::default());
            let task = ctrl.state.operation_mut(id).unwrap();
            assert!(!task.is_running);
            assert_eq!(task.cancelled, cancelled);
            assert_eq!(task.simple_percent, Some(if cancelled { 37 } else { 100 }));
        }
    }
}
