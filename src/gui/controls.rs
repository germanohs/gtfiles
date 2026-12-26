//! Peças pequenas usadas por mais de uma tela.
use kit_rune::prelude::*;
use kit_rune::rune::Icon;
use kit_rune::rune_kit::{ButtonVariant, Checkbox, CheckboxMetrics, IconButton, IconButtonVariant};

use super::icons;

/// Passa a altura do tema explicitamente para evitar uma leitura do campo
/// opcional ausente na versão otimizada do Rune.
pub(super) fn checkbox(k: &Kit, checked: bool) -> Checkbox {
    let metrics = k
        .metrics
        .checkbox_metrics
        .unwrap_or_else(|| CheckboxMetrics::kit(k));
    Checkbox::new(checked).line_height(metrics.label_line_height)
}

/// Botão só com o ícone; o nome vira a dica e o que o leitor de tela fala.
pub(super) fn tool(glyph: &'static Icon, name: &str) -> IconButton {
    IconButton::new(glyph)
        .variant(IconButtonVariant::Ghost)
        .label(name)
        .help(name)
}

/// Botão discreto com ícone e rótulo.
pub(super) fn quiet(glyph: &'static Icon, label: &str) -> Button {
    Button::new(label).variant(ButtonVariant::Ghost).icon(glyph)
}

/// Risco vertical entre grupos de botões.
pub(super) fn separator(k: &Kit) -> El {
    el().w(1.0).h(20.0).mx(4.0).fill(k.c.border_base)
}

pub(super) fn volume_icon(volume: &crate::platform::StorageVolume) -> &'static Icon {
    if volume.is_encrypted {
        &icon::LOCK
    } else if volume.is_removable {
        &icons::USB
    } else {
        &icons::HARD_DRIVE
    }
}
