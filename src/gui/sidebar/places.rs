//! Grupos de favoritos, unidades e rede.
use eframe::egui::{self, RichText};
use std::path::Path;

use super::Action;
use crate::core::models::{IconKind, format_size};
use crate::fluent::{self, icon as I};
use crate::gui::app::GtApp;
use crate::gui::controls::{menu_choice, volume_icon};
use crate::gui::network_dialog::NetworkForm;
use crate::platform::StorageVolume;

impl GtApp {
    pub(super) fn favorites_group(
        &mut self,
        ui: &mut egui::Ui,
        current: &Path,
        action: &mut Option<Action>,
    ) {
        let open = self.section_header(ui, "favoritos", t!("Favoritos", "Favorites"), |app, ui| {
            let fav = app.ctrl.state.is_favorite();
            if fluent::icon_button_small(
                ui,
                if fav { I::X } else { I::PLUS },
                if fav {
                    t!(
                        "Remover a pasta atual dos favoritos",
                        "Remove the current folder from favorites"
                    )
                } else {
                    t!(
                        "Favoritar a pasta atual",
                        "Add the current folder to favorites"
                    )
                },
                22.0,
            )
            .clicked()
            {
                app.ctrl.toggle_favorite();
            }
        });
        if !open {
            return;
        }
        let favorites = &self.ctrl.state.favorites;
        if favorites.is_empty() {
            ui.label(
                RichText::new(t!(
                    "   Use + para fixar a pasta atual",
                    "   Use + to pin the current folder"
                ))
                .size(11.5)
                .color(fluent::pal().text_tertiary),
            );
        }
        let star = fluent::kind_color(IconKind::Folder);
        for f in favorites {
            let r = Self::sidebar_row(ui, I::STAR, star, &f.name, None, current == f.path);
            if r.clicked() {
                *action = Some(Action::Open(f.path.clone()));
            }
            Self::drop_target(&mut self.drag, ui, r.rect, &f.path);
            fluent::context_menu(&r, |ui| {
                if menu_choice(
                    ui,
                    Some(I::PLUS),
                    t!("Abrir em nova aba", "Open in new tab"),
                    "",
                ) {
                    *action = Some(Action::NewTab(f.path.clone()));
                }
                if menu_choice(
                    ui,
                    Some(I::X),
                    t!("Remover dos favoritos", "Remove from favorites"),
                    "",
                ) {
                    *action = Some(Action::RemoveFavorite(f.path.clone()));
                }
            });
        }
    }

    pub(super) fn volumes_group(
        &mut self,
        ui: &mut egui::Ui,
        current: &Path,
        action: &mut Option<Action>,
    ) {
        let open = self.section_header(
            ui,
            "unidades",
            t!("Este computador", "This computer"),
            |app, ui| {
                if fluent::icon_button_small(
                    ui,
                    I::ARROWS_CLOCKWISE,
                    t!(
                        "Atualizar discos e partições",
                        "Refresh disks and partitions"
                    ),
                    22.0,
                )
                .clicked()
                {
                    app.ctrl.refresh_sidebar_data();
                }
            },
        );
        if !open {
            return;
        }
        let p = fluent::pal();
        let root = crate::platform::paths::fallback_root();
        for (i, v) in self.ctrl.state.storage_volumes.iter().enumerate() {
            let color = if v.is_mounted() {
                p.success
            } else {
                p.text_tertiary
            };
            let active = v
                .mount_point
                .as_ref()
                .is_some_and(|m| current.starts_with(m) && *m != root)
                || (v.is_system_root && current == root);
            let size = (v.size_bytes > 0).then(|| format_size(v.size_bytes));
            // O nome do volume já traz o tamanho ("vmWin · 341,80 GB"): não repete à direita.
            let size = size.filter(|sz| !v.display_name.contains(sz.as_str()));
            let r = Self::sidebar_row(
                ui,
                volume_icon(v),
                color,
                &v.display_name,
                size.as_deref(),
                active,
            );
            let r = r.on_hover_text(&v.tooltip);
            if let Some(mp) = &v.mount_point {
                Self::drop_target(&mut self.drag, ui, r.rect, mp);
            }
            if r.clicked() {
                *action = Some(match &v.mount_point {
                    Some(mount_point) => Action::Open(mount_point.clone()),
                    None => Action::Mount(i),
                });
            }
            fluent::context_menu(&r, |ui| volume_menu(ui, i, v, action));
        }
    }

    pub(super) fn network_group(
        &mut self,
        ui: &mut egui::Ui,
        current: &Path,
        action: &mut Option<Action>,
    ) {
        let open = self.section_header(ui, "rede", t!("Rede", "Network"), |app, ui| {
            if fluent::icon_button_small(
                ui,
                I::PLUS,
                t!("Conectar a servidor…", "Connect to server…"),
                22.0,
            )
            .clicked()
            {
                app.network = Some(NetworkForm::default());
            }
        });
        if !open {
            return;
        }
        self.mounted_shares(ui, current, action);
        self.saved_servers(ui, action);
        let r = Self::sidebar_row(
            ui,
            I::GLOBE,
            fluent::accent().fill,
            t!("Conectar a servidor…", "Connect to server…"),
            None,
            false,
        );
        if r.clicked() {
            self.network = Some(NetworkForm::default());
        }
    }

    fn mounted_shares(&mut self, ui: &mut egui::Ui, current: &Path, action: &mut Option<Action>) {
        let shares = &self.ctrl.state.mounted_network_shares;
        for (i, s) in shares.iter().enumerate() {
            let active = current.starts_with(&s.mount_point);
            let r = Self::sidebar_row(
                ui,
                I::SHARE_NETWORK,
                fluent::pal().success,
                &s.display_name,
                Some(&s.protocol_label),
                active,
            );
            let r = r.on_hover_ui(|ui| {
                ui.label(format!("{}\n{}", s.source, s.mount_point.display()));
            });
            if r.clicked() {
                *action = Some(Action::Open(s.mount_point.clone()));
            }
            Self::drop_target(&mut self.drag, ui, r.rect, &s.mount_point);
            fluent::context_menu(&r, |ui| {
                if menu_choice(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "") {
                    *action = Some(Action::Navigate(s.mount_point.clone()));
                }
                if menu_choice(ui, Some(I::PLUGS), t!("Desconectar", "Disconnect"), "") {
                    *action = Some(Action::Disconnect(i));
                }
            });
        }
    }

    /// Atalhos de servidores que não estão conectados.
    fn saved_servers(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let bookmarks = &self.ctrl.state.settings.network_bookmarks;
        for (i, bm) in bookmarks.iter().enumerate() {
            let mounted = self
                .ctrl
                .state
                .mounted_network_shares
                .iter()
                .any(|s| crate::core::network_models::mounted_share_matches_bookmark(s, bm));
            if mounted {
                continue;
            }
            let r = Self::sidebar_row(
                ui,
                I::COMPUTER_TOWER,
                fluent::pal().text_tertiary,
                &bm.name,
                Some(bm.protocol.short_badge()),
                false,
            );
            let r = r.on_hover_ui(|ui| {
                ui.label(bm.display_uri());
            });
            if r.clicked() {
                self.network = Some(NetworkForm::from_bookmark(bm));
            }
            fluent::context_menu(&r, |ui| {
                if menu_choice(
                    ui,
                    Some(I::PLUGS_CONNECTED),
                    t!("Conectar…", "Connect…"),
                    "",
                ) {
                    self.network = Some(NetworkForm::from_bookmark(bm));
                }
                if menu_choice(
                    ui,
                    Some(I::TRASH),
                    t!("Remover atalho", "Remove shortcut"),
                    "",
                ) {
                    *action = Some(Action::RemoveBookmark(i));
                }
            });
        }
    }
}

fn volume_menu(ui: &mut egui::Ui, i: usize, v: &StorageVolume, action: &mut Option<Action>) {
    if let Some(mp) = &v.mount_point {
        if menu_choice(ui, Some(I::FOLDER_OPEN), t!("Abrir", "Open"), "") {
            *action = Some(Action::Navigate(mp.clone()));
        }
        if menu_choice(
            ui,
            Some(I::PLUS),
            t!("Abrir em nova aba", "Open in new tab"),
            "",
        ) {
            *action = Some(Action::NewTab(mp.clone()));
        }
    } else if v.device_path.is_some() {
        let label = if v.is_encrypted {
            t!("Desbloquear e montar…", "Unlock and mount…")
        } else {
            t!("Montar", "Mount")
        };
        if menu_choice(ui, Some(I::LOCK_OPEN), label, "") {
            *action = Some(Action::Mount(i));
        }
    }
    if (v.is_mounted() || v.device_path.is_some())
        && menu_choice(ui, Some(I::INFO), t!("Propriedades", "Properties"), "")
    {
        *action = Some(Action::Properties(i));
    }
    if v.is_mounted() && !v.is_system_root && v.device_path.is_some() {
        fluent::divider(ui);
        if menu_choice(ui, Some(I::EJECT), t!("Desmontar", "Unmount"), "") {
            *action = Some(Action::Unmount(i, false));
        }
        if v.is_removable
            && menu_choice(
                ui,
                Some(I::EJECT),
                t!("Ejetar com segurança", "Safely eject"),
                "",
            )
        {
            *action = Some(Action::Unmount(i, true));
        }
    }
}
