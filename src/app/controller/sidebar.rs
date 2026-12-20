use super::ExplorerController;
use crate::app::state::UiEvent;
use crate::core::models::{Place, folder_display_name, sort_places_ci};
use crate::core::network_models::{MountedNetworkShare, NetworkBookmark, NetworkConnectRequest};
use crate::platform::{network, storage};
use std::path::{Path, PathBuf};
use std::thread;

fn fetch_sidebar_data() -> (
    Vec<crate::platform::StorageVolume>,
    Vec<MountedNetworkShare>,
) {
    thread::scope(|scope| {
        let volumes = scope.spawn(storage::list_storage_volumes);
        let shares = network::list_mounted_network_shares();
        (volumes.join().unwrap_or_default(), shares)
    })
}

impl ExplorerController {
    pub fn poll_storage_hotplug(&mut self) {
        if !self.sidebar_refreshing {
            self.start_sidebar_refresh(true);
        }
    }

    pub fn refresh_sidebar_data(&mut self) {
        if self.sidebar_refreshing {
            // Um pedido explícito pode chegar depois de o worker já ter lido as montagens.
            self.sidebar_pending = true;
        } else {
            self.start_sidebar_refresh(false);
        }
    }

    fn start_sidebar_refresh(&mut self, check_changes: bool) {
        let last_sig = self.state.last_storage_signature;
        self.sidebar_refreshing = self.background("gt-sidebar", move |_| {
            let sig = storage::storage_state_signature();
            if check_changes && sig == last_sig {
                return UiEvent::SidebarUnchanged;
            }
            let (storage_volumes, mounted_network_shares) = fetch_sidebar_data();
            UiEvent::SidebarRefreshed {
                sig,
                storage_volumes,
                mounted_network_shares,
                notify_hotplug: check_changes,
            }
        });
    }

    pub(super) fn finish_sidebar_refresh(&mut self) {
        self.sidebar_refreshing = false;
        if std::mem::take(&mut self.sidebar_pending) {
            self.refresh_sidebar_data();
        }
    }

    pub fn toggle_favorite(&mut self) {
        let cur = self.state.active_tab().current_path.clone();
        self.toggle_favorite_path(&cur);
    }

    pub fn toggle_favorite_path(&mut self, cur: &Path) {
        if let Some(pos) = self.state.favorites.iter().position(|f| f.path == cur) {
            self.state.favorites.remove(pos);
            self.state.status = t!(
                "Pasta removida dos favoritos.",
                "Folder removed from favorites."
            )
            .to_string();
        } else {
            self.state.favorites.push(Place {
                name: folder_display_name(cur),
                path: cur.to_path_buf(),
            });
            sort_places_ci(&mut self.state.favorites);
            self.state.status = t!(
                "Pasta adicionada aos favoritos.",
                "Folder added to favorites."
            )
            .to_string();
        }
        self.persist_favorites();
    }

    pub fn remove_favorite(&mut self, path: &Path) {
        self.state.favorites.retain(|f| f.path != path);
        self.persist_favorites();
    }

    fn persist_favorites(&mut self) {
        self.state.settings.favorites = self
            .state
            .favorites
            .iter()
            .map(|f| f.path.to_string_lossy().into_owned())
            .collect();
        self.state.save_settings();
    }

    pub fn save_network_bookmark(&mut self, bookmark: NetworkBookmark) {
        let normalized = bookmark.normalized();
        let name = normalized.name.clone();
        self.state.settings.upsert_network_bookmark(normalized);
        self.state.save_settings();
        self.state.status = tf!(
            "Conexão de rede salva: {name}",
            "Network connection saved: {name}"
        );
    }

    pub fn delete_network_bookmark(&mut self, bookmark: &NetworkBookmark) {
        let name = bookmark.name.clone();
        if self.state.settings.remove_network_bookmark(bookmark) {
            self.state.save_settings();
            self.state.status = tf!(
                "Conexão de rede removida: {name}",
                "Network connection removed: {name}"
            );
        }
    }

    pub fn load_tree_children(&self, node_id: u64, path: PathBuf) {
        let show_hidden = self.state.show_hidden;
        let failed = move |err: std::io::Error| UiEvent::TreeChildrenLoaded {
            node_id,
            children: Vec::new(),
            error: Some(err.to_string()),
        };
        if let Err(err) = self.tx.spawn("gt-tree-load", move |_| {
            Some(
                match crate::app::directory::read_children(&path, show_hidden) {
                    Ok(children) => UiEvent::TreeChildrenLoaded {
                        node_id,
                        children,
                        error: None,
                    },
                    Err(err) => failed(err),
                },
            )
        }) {
            let _ = self.tx.send(failed(err));
        }
    }

    pub fn mount_volume(&mut self, device_path: PathBuf, label: String) {
        self.state.status = tf!("Montando {label}…", "Mounting {label}…");
        self.start_mount("gt-mount", label, move || {
            storage::mount_block_device(&device_path)
        });
    }

    pub fn unlock_and_mount_luks(
        &mut self,
        device_path: PathBuf,
        label: String,
        passphrase: String,
    ) {
        self.state.status = tf!("Desbloqueando {label}…", "Unlocking {label}…");
        self.start_mount("gt-luks", label, move || {
            storage::unlock_and_mount_luks(&device_path, &passphrase)
        });
    }

    fn start_mount(
        &mut self,
        name: &str,
        label: String,
        mount: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    ) {
        self.background(name, move |_| match mount() {
            Ok(mount_point) => UiEvent::VolumeMounted { label, mount_point },
            Err(message) => UiEvent::VolumeMountFailed { label, message },
        });
    }

    pub fn unmount_or_eject_volume(
        &mut self,
        device_path: PathBuf,
        parent_disk: Option<PathBuf>,
        label: String,
        eject: bool,
    ) {
        self.state.status = if eject {
            tf!("Ejetando {label}…", "Ejecting {label}…")
        } else {
            tf!("Desmontando {label}…", "Unmounting {label}…")
        };
        self.background("gt-unmount", move |_| {
            let res = if eject {
                storage::eject_block_device(&device_path, parent_disk.as_deref())
            } else {
                storage::unmount_block_device(&device_path)
            };
            match res {
                Ok(()) => UiEvent::VolumeUnmounted {
                    label,
                    ejected: eject,
                },
                Err(message) => UiEvent::VolumeUnmountFailed { label, message },
            }
        });
    }

    pub fn connect_network(&mut self, req: NetworkConnectRequest) {
        let label = req.display_label();
        self.state.status = tf!("Conectando em {label}…", "Connecting to {label}…");
        self.background(
            "gt-net-connect",
            move |_| match network::connect_network_share(&req) {
                Ok(mount_point) => UiEvent::NetworkConnected { label, mount_point },
                Err(message) => UiEvent::NetworkConnectFailed { label, message },
            },
        );
    }

    pub fn disconnect_network(&mut self, share: MountedNetworkShare) {
        let label = share.display_name.clone();
        self.state.status = tf!("Desconectando {label}…", "Disconnecting {label}…");
        self.background(
            "gt-net-disconnect",
            move |_| match network::disconnect_network_share(&share) {
                Ok(()) => UiEvent::NetworkDisconnected { label },
                Err(message) => UiEvent::NetworkDisconnectFailed { label, message },
            },
        );
    }
}
