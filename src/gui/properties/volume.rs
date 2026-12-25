//! Conteúdo da janela para uma unidade.
use eframe::egui::{self, Align, Layout, RichText};

use super::data::VolumeProps;
use super::{size_with_bytes, title_row};
use crate::core::models::format_size;
use crate::fluent;
use crate::gui::controls::volume_icon;
use crate::platform::StorageVolume;
use crate::platform::fs_ops::DiskSpace;

pub(super) fn body(ui: &mut egui::Ui, v: &VolumeProps) {
    let vol = &v.volume;
    let kind = if vol.is_removable {
        t!("Unidade removível", "Removable drive")
    } else {
        t!("Disco local", "Local disk")
    };
    let fs = if vol.fs_type.is_empty() {
        String::new()
    } else {
        format!(" · {}", vol.fs_type)
    };
    title_row(
        ui,
        volume_icon(vol),
        fluent::accent().fill,
        &vol.display_name,
        &format!("{kind}{fs}"),
    );
    ui.add_space(10.0);
    fluent::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        match &v.space {
            Some(space) if space.total > 0 => space_usage(ui, space),
            _ => space_unknown(ui, vol),
        }
    });
    ui.add_space(10.0);
    fluent::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !vol.fs_type.is_empty() {
            fluent::kv_row(ui, t!("Sistema de arquivos", "File system"), &vol.fs_type);
        }
        if let Some(d) = &vol.device_path {
            fluent::kv_row(ui, t!("Dispositivo", "Device"), &d.to_string_lossy());
        }
        if let Some(d) = &vol.parent_disk {
            fluent::kv_row(ui, t!("Disco", "Disk"), &d.to_string_lossy());
        }
        if vol.size_bytes > 0 && v.space.is_some() {
            fluent::kv_row(
                ui,
                t!("Partição", "Partition"),
                &format_size(vol.size_bytes),
            );
        }
        fluent::kv_row(
            ui,
            t!("Montada em", "Mounted at"),
            &vol.mount_point
                .as_ref()
                .map(|m| m.to_string_lossy().into_owned())
                .unwrap_or_else(|| t!("Não montada", "Not mounted").into()),
        );
        if vol.is_encrypted {
            fluent::kv_row(ui, t!("Criptografia", "Encryption"), "LUKS");
        }
    });
}

fn space_usage(ui: &mut egui::Ui, sp: &DiskSpace) {
    let p = fluent::pal();
    let used = sp.used();
    let frac = used as f64 / sp.total as f64;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t!("Espaço em disco", "Disk space")).font(fluent::semibold_font(13.0)),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let col = if frac >= 0.9 {
                p.critical
            } else {
                fluent::accent().text
            };
            fluent::tag(ui, &tf!("{:.0}% usado", "{:.0}% used", frac * 100.0), col);
        });
    });
    ui.add_space(8.0);
    let w = ui.available_width();
    fluent::usage_bar(ui, frac as f32, w);
    ui.add_space(10.0);
    let used_col = if frac >= 0.9 {
        p.critical
    } else {
        fluent::accent().fill
    };
    fluent::legend_row(ui, used_col, t!("Usado", "Used"), &size_with_bytes(used));
    fluent::legend_row(
        ui,
        p.control_strong_disabled,
        t!("Livre", "Free"),
        &size_with_bytes(sp.available),
    );
    if sp.free > sp.available {
        fluent::kv_row(
            ui,
            t!("Reservado (root)", "Reserved (root)"),
            &format_size(sp.free - sp.available),
        );
    }
    fluent::divider(ui);
    fluent::kv_row(ui, t!("Capacidade", "Capacity"), &size_with_bytes(sp.total));
}

fn space_unknown(ui: &mut egui::Ui, vol: &StorageVolume) {
    if vol.size_bytes > 0 {
        fluent::kv_row(ui, t!("Tamanho", "Size"), &size_with_bytes(vol.size_bytes));
    }
    let msg = if vol.is_mounted() {
        t!(
            "Não foi possível ler o espaço livre desta unidade.",
            "Could not read the free space of this drive."
        )
    } else {
        t!(
            "Monte a unidade para ver o espaço usado e livre.",
            "Mount the drive to see the used and free space."
        )
    };
    ui.label(
        RichText::new(msg)
            .size(12.0)
            .color(fluent::pal().text_secondary),
    );
}
