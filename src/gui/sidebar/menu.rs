//! Itens do menu do botão direito de cada tipo de linha do painel.
use std::path::Path;

use kit_rune::prelude::*;
use kit_rune::rune_kit::MenuEntry;

use super::SidebarTarget;
use crate::gui::app::GtApp;
use crate::gui::icons;
use crate::gui::menus::entry;
use crate::gui::network_dialog::NetworkForm;
use crate::platform::StorageVolume;

impl GtApp {
    pub(in crate::gui) fn sidebar_entries(&self, target: &SidebarTarget) -> Vec<MenuEntry> {
        match target.clone() {
            SidebarTarget::Folder(path) => self.tree_entries(&path),
            SidebarTarget::Favorite(path) => vec![
                new_tab_entry(&path),
                entry(
                    Some(&icon::X),
                    t!("Remover dos favoritos", "Remove from favorites"),
                    "",
                    true,
                    move |s, _| s.ctrl.remove_favorite(&path),
                ),
            ],
            SidebarTarget::Volume(volume) => volume_entries(&volume),
            SidebarTarget::Share(share) => vec![
                open_entry(&share.mount_point),
                entry(
                    Some(&icons::PLUGS),
                    t!("Desconectar", "Disconnect"),
                    "",
                    true,
                    move |s, _| s.ctrl.disconnect_network(share.clone()),
                ),
            ],
            SidebarTarget::Server(server) => {
                let removed = server.clone();
                vec![
                    entry(
                        Some(&icons::PLUGS_CONNECTED),
                        t!("Conectar…", "Connect…"),
                        "",
                        true,
                        move |s, _| s.network = Some(NetworkForm::from_bookmark(&server)),
                    ),
                    entry(
                        Some(&icon::TRASH),
                        t!("Remover atalho", "Remove shortcut"),
                        "",
                        true,
                        move |s, _| s.ctrl.delete_network_bookmark(&removed),
                    ),
                ]
            }
        }
    }

    /// Itens de uma pasta da árvore.
    fn tree_entries(&self, path: &Path) -> Vec<MenuEntry> {
        let folder = || path.to_path_buf();
        let duplicate = folder();
        let (cut, copied, into, shown, favorite) =
            (folder(), folder(), folder(), folder(), folder());
        let mut entries = vec![
            entry(
                Some(&icons::SCISSORS),
                t!("Recortar", "Cut"),
                shortcut!("X"),
                true,
                move |s, _| s.put_paths_on_clipboard(vec![cut.clone()], true),
            ),
            entry(
                Some(&icon::COPY),
                t!("Copiar", "Copy"),
                shortcut!("C"),
                true,
                move |s, _| s.put_paths_on_clipboard(vec![copied.clone()], false),
            ),
            entry(
                Some(&icons::DUPLICATE),
                t!("Duplicar", "Duplicate"),
                "",
                path.parent().is_some(),
                move |s, _| s.duplicate(vec![duplicate.clone()]),
            ),
            entry(
                Some(&icon::CLIPBOARD),
                t!("Colar dentro", "Paste inside"),
                shortcut!("V"),
                true,
                move |s, _| s.paste_into(Some(into.clone()), false),
            ),
            MenuEntry::Separator,
            new_tab_entry(path),
        ];
        entries.extend(self.terminal_entries(path, ""));
        let is_favorite = self.ctrl.state.favorites.iter().any(|f| f.path == path);
        entries.extend([
            entry(
                Some(&icon::INFO),
                t!("Propriedades", "Properties"),
                "",
                true,
                move |s, _| s.open_properties(vec![shown.clone()]),
            ),
            MenuEntry::Separator,
            entry(
                Some(&icon::STAR),
                if is_favorite {
                    t!("Remover dos favoritos", "Remove from favorites")
                } else {
                    t!("Favoritar", "Add to favorites")
                },
                "",
                true,
                move |s, _| s.ctrl.toggle_favorite_path(&favorite),
            ),
        ]);
        entries
    }
}

fn open_entry(path: &Path) -> MenuEntry {
    let path = path.to_path_buf();
    entry(
        Some(&icon::FOLDER_OPEN),
        t!("Abrir", "Open"),
        "",
        true,
        move |s, _| {
            s.navigate(path.clone());
        },
    )
}

fn new_tab_entry(path: &Path) -> MenuEntry {
    let path = path.to_path_buf();
    entry(
        Some(&icon::PLUS),
        t!("Abrir em nova aba", "Open in new tab"),
        "",
        true,
        move |s, _| s.open_tab(path.clone()),
    )
}

/// Item que desmonta a unidade ou, com `eject`, também a desliga.
fn unmount_entry(volume: &StorageVolume, label: &str, eject: bool) -> Option<MenuEntry> {
    let device = volume.device_path.clone()?;
    let (disk, name) = (volume.parent_disk.clone(), volume.display_name.clone());
    Some(entry(Some(&icons::EJECT), label, "", true, move |s, _| {
        s.ctrl
            .unmount_or_eject_volume(device.clone(), disk.clone(), name.clone(), eject);
    }))
}

fn volume_entries(volume: &StorageVolume) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if let Some(mount_point) = &volume.mount_point {
        entries.extend([open_entry(mount_point), new_tab_entry(mount_point)]);
    } else if volume.device_path.is_some() {
        let label = if volume.is_encrypted {
            t!("Desbloquear e montar…", "Unlock and mount…")
        } else {
            t!("Montar", "Mount")
        };
        let volume = volume.clone();
        entries.push(entry(
            Some(&icons::LOCK_OPEN),
            label,
            "",
            true,
            move |s, _| s.mount(&volume),
        ));
    }
    if volume.is_mounted() || volume.device_path.is_some() {
        let volume = volume.clone();
        entries.push(entry(
            Some(&icon::INFO),
            t!("Propriedades", "Properties"),
            "",
            true,
            move |s, _| s.open_volume_properties(volume.clone()),
        ));
    }
    if volume.is_mounted() && !volume.is_system_root && volume.device_path.is_some() {
        entries.push(MenuEntry::Separator);
        entries.extend(unmount_entry(volume, t!("Desmontar", "Unmount"), false));
        if volume.is_removable {
            let label = t!("Ejetar com segurança", "Safely eject");
            entries.extend(unmount_entry(volume, label, true));
        }
    }
    entries
}
