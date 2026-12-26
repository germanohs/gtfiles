//! Grupos de favoritos, unidades e rede.
use std::path::Path;

use kit_rune::prelude::*;

use super::{Line, SidebarTarget, line, lines, with_menu};
use crate::core::models::{IconKind, format_size};
use crate::core::network_models::{NetworkBookmark, mounted_share_matches_bookmark};
use crate::gui::app::GtApp;
use crate::gui::controls::{tool, volume_icon};
use crate::gui::filelist::kind_color;
use crate::gui::icons;
use crate::gui::network_dialog::NetworkForm;
use crate::platform::StorageVolume;
use crate::platform::paths::fallback_root;

impl GtApp {
    fn current_folder(&self) -> &Path {
        &self.ctrl.state.active_tab().current_path
    }

    pub(super) fn favorites_group(&self, k: &Kit) -> El {
        let label = t!("Favoritos", "Favorites");
        let pin = if self.ctrl.state.is_favorite() {
            tool(
                &icon::X,
                t!(
                    "Remover a pasta atual dos favoritos",
                    "Remove the current folder from favorites"
                ),
            )
        } else {
            tool(
                &icon::PLUS,
                t!(
                    "Favoritar a pasta atual",
                    "Add the current folder to favorites"
                ),
            )
        };
        let pin = pin.on_press(|s: &mut GtApp| s.ctrl.toggle_favorite());
        self.section(k, "favoritos", label, pin, || {
            let favorites = &self.ctrl.state.favorites;
            if favorites.is_empty() {
                return text(t!(
                    "Use + para fixar a pasta atual",
                    "Use + to pin the current folder"
                ))
                .font(kit_rune::theme::TINY)
                .color(k.c.text_muted)
                .wrap()
                .pl(32.0)
                .pr(8.0)
                .py(4.0);
            }
            let current = self.current_folder();
            let rows = favorites.iter().enumerate().map(|(i, favorite)| {
                let path = favorite.path.clone();
                let row = line(
                    k,
                    Line {
                        lead: None,
                        glyph: &icon::STAR,
                        color: kind_color(k, IconKind::Folder),
                        name: &favorite.name,
                        note: None,
                        tip: None,
                        active: current == favorite.path,
                    },
                )
                .key(format!("favorite-{i}"))
                .on_press(move |s: &mut GtApp| s.open_place(&path));
                let row = self.drop_zone(row, k, &favorite.path);
                with_menu(row, SidebarTarget::Favorite(favorite.path.clone()))
            });
            lines(label, rows)
        })
    }

    pub(super) fn volumes_group(&self, k: &Kit) -> El {
        let label = t!("Este computador", "This computer");
        let refresh = tool(
            &icon::ARROWS_CLOCKWISE,
            t!(
                "Atualizar discos e partições",
                "Refresh disks and partitions"
            ),
        )
        .on_press(|s: &mut GtApp| s.ctrl.refresh_sidebar_data());
        self.section(k, "unidades", label, refresh, || {
            let volumes = self.ctrl.state.storage_volumes.iter().enumerate();
            lines(label, volumes.map(|(i, v)| self.volume_row(k, i, v)))
        })
    }

    fn volume_row(&self, k: &Kit, i: usize, volume: &StorageVolume) -> El {
        let current = self.current_folder();
        let root = fallback_root();
        let active = volume
            .mount_point
            .as_ref()
            .is_some_and(|m| current.starts_with(m) && *m != root)
            || (volume.is_system_root && current == root);
        let size = (volume.size_bytes > 0).then(|| format_size(volume.size_bytes));
        // O nome do volume já traz o tamanho ("vmWin · 341,80 GB"): não repete à direita.
        let size = size.filter(|size| !volume.display_name.contains(size.as_str()));
        let mounted = volume.is_mounted();
        // O estado não fica só na cor do ícone: a unidade não montada leva um plugue solto, e a
        // dica diz por extenso.
        let unplugged = || {
            icon(&icons::PLUGS, 14.0)
                .color(k.c.text_muted)
                .a11y_hidden()
        };
        let pressed = volume.clone();
        let row = line(
            k,
            Line {
                lead: None,
                glyph: volume_icon(volume),
                color: if mounted {
                    k.c.success.icon
                } else {
                    k.c.text_muted
                },
                name: &volume.display_name,
                note: size.as_deref(),
                tip: Some(volume.tooltip.clone()),
                active,
            },
        )
        .children((!mounted).then(unplugged))
        .key(format!("volume-{i}"))
        .on_press(move |s: &mut GtApp| match &pressed.mount_point {
            Some(mount_point) => s.open_place(mount_point),
            None => s.mount(&pressed),
        });
        let row = match &volume.mount_point {
            Some(mount_point) => self.drop_zone(row, k, mount_point),
            None => row,
        };
        with_menu(row, SidebarTarget::Volume(volume.clone()))
    }

    /// Monta a unidade. A criptografada pede a senha antes.
    pub(super) fn mount(&mut self, volume: &StorageVolume) {
        let Some(device) = volume.device_path.clone() else {
            return;
        };
        let label = volume.display_name.clone();
        if volume.is_encrypted {
            self.open_luks_password(device, label);
        } else {
            self.ctrl.mount_volume(device, label);
        }
    }

    pub(super) fn network_group(&self, k: &Kit) -> El {
        let label = t!("Rede", "Network");
        let connect = t!("Conectar a servidor…", "Connect to server…");
        let add = tool(&icon::PLUS, connect)
            .on_press(|s: &mut GtApp| s.network = Some(Default::default()));
        self.section(k, "rede", label, add, || {
            let row = line(
                k,
                Line {
                    lead: None,
                    glyph: &icon::GLOBE,
                    color: k.c.text_accent,
                    name: connect,
                    note: None,
                    tip: None,
                    active: false,
                },
            )
            .key("connect")
            .role("button")
            .on_press(|s: &mut GtApp| s.network = Some(Default::default()));
            let rows = self.mounted_shares(k).chain(self.saved_servers(k));
            lines(label, rows.chain([row]))
        })
    }

    fn mounted_shares<'a>(&'a self, k: &'a Kit) -> impl Iterator<Item = El> + 'a {
        let current = self.current_folder();
        let shares = self.ctrl.state.mounted_network_shares.iter().enumerate();
        shares.map(move |(i, share)| {
            let path = share.mount_point.clone();
            let row = line(
                k,
                Line {
                    lead: None,
                    glyph: &icons::SHARE_NETWORK,
                    color: k.c.success.icon,
                    name: &share.display_name,
                    note: Some(&share.protocol_label),
                    tip: Some(format!("{}\n{}", share.source, share.mount_point.display())),
                    active: current.starts_with(&share.mount_point),
                },
            )
            .key(format!("share-{i}"))
            .on_press(move |s: &mut GtApp| s.open_place(&path));
            let row = self.drop_zone(row, k, &share.mount_point);
            with_menu(row, SidebarTarget::Share(share.clone()))
        })
    }

    /// Atalhos de servidores que não estão conectados.
    fn saved_servers<'a>(&'a self, k: &'a Kit) -> impl Iterator<Item = El> + 'a {
        let st = &self.ctrl.state;
        let mounted = |server: &NetworkBookmark| {
            let mut shares = st.mounted_network_shares.iter();
            shares.any(|share| mounted_share_matches_bookmark(share, server))
        };
        let servers = st.settings.network_bookmarks.iter().enumerate();
        servers
            .filter(move |(_, server)| !mounted(server))
            .map(move |(i, server)| {
                let pressed = server.clone();
                let row = line(
                    k,
                    Line {
                        lead: None,
                        glyph: &icons::COMPUTER_TOWER,
                        color: k.c.text_muted,
                        name: &server.name,
                        note: Some(server.protocol.short_badge()),
                        tip: Some(server.display_uri()),
                        active: false,
                    },
                )
                .key(format!("server-{i}"))
                .on_press(move |s: &mut GtApp| {
                    s.network = Some(NetworkForm::from_bookmark(&pressed));
                });
                with_menu(row, SidebarTarget::Server(server.clone()))
            })
    }
}
