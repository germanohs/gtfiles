//! Mensagens das threads de trabalho para a interface.
use std::path::PathBuf;

use super::{TransferChange, TransferConflict};
use crate::app::search_service::{FileSearchProgress, FileSearchResult};
use crate::core::models::{ExplorerItem, SortColumn};
use crate::core::network_models::MountedNetworkShare;
use crate::core::operation_progress::{OperationProgress, OperationResult};
use crate::core::search_results::ResultRows;
use crate::platform::StorageVolume;

/// Messages sent from background worker threads back to any UI main thread.
pub enum UiEvent {
    DirectoryPreview {
        version: u64,
        items: Vec<ExplorerItem>,
    },
    DirectoryLoaded {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        watch: Option<crate::app::directory::Watch>,
        prepared: (Vec<usize>, (SortColumn, bool), String),
        version: u64,
        items: Vec<ExplorerItem>,
        status: String,
    },
    DirectoryLoadFailed {
        version: u64,
        message: String,
    },
    AdvancedSearchProgress {
        version: u64,
        progress: FileSearchProgress,
        literal: bool,
    },
    AdvancedSearchFinished {
        result_rows: ResultRows,
        items: Vec<ExplorerItem>,
        visible: Vec<usize>,
        order: (SortColumn, bool),
        version: u64,
        result: FileSearchResult,
        literal: bool,
    },
    OperationProgress {
        version: u64,
        progress: OperationProgress,
    },
    TransferBlocked {
        id: u64,
        reason: Result<TransferConflict, String>,
    },
    OperationFinished {
        version: u64,
        result: OperationResult,
        change: Option<TransferChange>,
    },
    ArchiveProgress {
        id: u64,
        percent: u8,
        label: String,
    },
    ArchiveFinished {
        id: u64,
        status: String,
        cancelled: bool,
        dialog_error: Option<String>,
    },
    TreeChildrenLoaded {
        node_id: u64,
        /// Nome e caminho de cada subpasta.
        children: Vec<(String, PathBuf)>,
    },
    VolumeMounted {
        label: String,
        mount_point: PathBuf,
    },
    VolumeMountFailed {
        label: String,
        message: String,
    },
    VolumeUnmounted {
        label: String,
        ejected: bool,
    },
    VolumeUnmountFailed {
        label: String,
        message: String,
    },
    NetworkConnected {
        label: String,
        mount_point: PathBuf,
    },
    NetworkConnectFailed {
        label: String,
        message: String,
    },
    NetworkDisconnected {
        label: String,
    },
    NetworkDisconnectFailed {
        label: String,
        message: String,
    },
    SidebarUnchanged,
    SidebarRefreshed {
        sig: u64,
        storage_volumes: Vec<StorageVolume>,
        mounted_network_shares: Vec<MountedNetworkShare>,
        notify_hotplug: bool,
    },
    DirectoryTreeExported {
        status: String,
        dialog_error: Option<String>,
    },
    SearchResultsExported {
        status: String,
        error: Option<String>,
    },
    RootOperationFinished {
        id: u64,
        status: String,
        dialog_error: Option<String>,
        refresh: bool,
    },
    /// Resultado da gravação das preferências em segundo plano.
    SettingsSaved(std::io::Result<PathBuf>),
}
