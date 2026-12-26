//! Conteúdo da janela para uma unidade.
use kit_rune::prelude::*;
use kit_rune::rune_kit::Progress;

use super::data::VolumeProps;
use super::parts::{divider, facts, heading, size_with_bytes, title_row};
use crate::core::models::format_size;
use crate::gui::controls::volume_icon;
use crate::platform::StorageVolume;
use crate::platform::fs_ops::DiskSpace;

/// Uso a partir do qual a unidade aparece como quase cheia.
const NEARLY_FULL: f64 = 0.9;

pub(super) fn body(k: &Kit, v: &VolumeProps) -> El {
    let vol = &v.volume;
    let kind = if vol.is_removable {
        t!("Unidade removível", "Removable drive")
    } else {
        t!("Disco local", "Local disk")
    };
    let kind = if vol.fs_type.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind} · {}", vol.fs_type)
    };
    let space = match &v.space {
        Some(space) if space.total > 0 => space_usage(k, space),
        _ => space_unknown(k, vol),
    };
    let mut rows = Vec::new();
    if !vol.fs_type.is_empty() {
        let label = t!("Sistema de arquivos", "File system");
        rows.push((label, vol.fs_type.clone()));
    }
    if let Some(device) = &vol.device_path {
        let label = t!("Dispositivo", "Device");
        rows.push((label, device.to_string_lossy().into_owned()));
    }
    if let Some(disk) = &vol.parent_disk {
        rows.push((t!("Disco", "Disk"), disk.to_string_lossy().into_owned()));
    }
    if vol.size_bytes > 0 && v.space.is_some() {
        rows.push((t!("Partição", "Partition"), format_size(vol.size_bytes)));
    }
    let mounted = vol.mount_point.as_ref().map_or_else(
        || t!("Não montada", "Not mounted").to_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    rows.push((t!("Montada em", "Mounted at"), mounted));
    if vol.is_encrypted {
        rows.push((t!("Criptografia", "Encryption"), "LUKS".to_owned()));
    }
    let glyph = volume_icon(vol);
    col()
        .w_full()
        .gap(16.0)
        .child(title_row(
            k,
            glyph,
            k.c.text_accent,
            &vol.display_name,
            &kind,
        ))
        .child(space)
        .child(divider(k))
        .child(facts(k, t!("Detalhes", "Details"), rows))
}

fn space_usage(k: &Kit, sp: &DiskSpace) -> El {
    let used = sp.used();
    let frac = used as f64 / sp.total as f64;
    let (state, fill) = if frac >= NEARLY_FULL {
        (k.c.danger, k.c.danger.fg)
    } else {
        (k.c.info, k.c.text_accent)
    };
    let title = t!("Espaço em disco", "Disk space");
    let percent = tf!("{:.0}% usado", "{:.0}% used", frac * 100.0);
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(heading(title).grow(1.0))
        .child(status(k, state, &percent));
    let bar = Progress::new(Some(frac as f32))
        .color(fill)
        .build(k)
        .label(title);
    let shares = [
        (t!("Usado", "Used"), used, fill),
        (t!("Livre", "Free"), sp.available, k.c.layer_04),
    ];
    let legend = shares.map(|(label, bytes, color)| {
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(el().size(10.0, 10.0).radius(3.0).fill(color).a11y_hidden())
            .child(text(label).font(k.ty.small).color(k.c.text_muted).w(102.0))
            .child(text(size_with_bytes(bytes)).font(k.ty.ui).shrink().wrap())
    });
    let mut totals = Vec::new();
    if sp.free > sp.available {
        let label = t!("Reservado (root)", "Reserved (root)");
        totals.push((label, format_size(sp.free - sp.available)));
    }
    totals.push((t!("Capacidade", "Capacity"), size_with_bytes(sp.total)));
    col()
        .w_full()
        .gap(12.0)
        .child(head)
        .child(bar)
        .child(col().w_full().gap(8.0).children(legend))
        .child(facts(k, title, totals))
}

fn space_unknown(k: &Kit, vol: &StorageVolume) -> El {
    let size = (vol.size_bytes > 0).then(|| {
        let row = (t!("Tamanho", "Size"), size_with_bytes(vol.size_bytes));
        facts(k, t!("Espaço em disco", "Disk space"), [row])
    });
    let note = if vol.is_mounted() {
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
    col()
        .w_full()
        .gap(8.0)
        .children(size)
        .child(text(note).font(k.ty.small).color(k.c.text_muted).wrap())
}
