//! Peças que as janelas de propriedades repetem.
use kit_rune::prelude::*;
use kit_rune::rune::Icon;
use kit_rune::rune_kit::Loader;
use kit_rune::theme;

use crate::build_info;
use crate::core::models::{format_integer, format_size};
use crate::gui::icons;

/// Largura dos rótulos de uma lista de dados.
const LABEL_W: f32 = 120.0;

/// Anel de andamento com o que está sendo feito.
pub(in crate::gui) fn waiting(k: &Kit, label: &str) -> El {
    row()
        .gap(8.0)
        .items_center()
        .role("status")
        .label(label)
        .child(Loader::new().color(k.c.text_accent).build(k))
        .child(
            text(label)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .shrink()
                .wrap(),
        )
}

/// Título de um grupo de dados.
pub(in crate::gui) fn heading(label: &str) -> El {
    text(label).role("heading").font(theme::HEADING)
}

/// Risco horizontal entre dois grupos.
pub(in crate::gui) fn divider(k: &Kit) -> El {
    el().w_full().h(1.0).fill(k.c.border_muted).a11y_hidden()
}

/// Rótulos e valores alinhados. Caminhos longos quebram em qualquer ponto.
pub(super) fn facts<L: Into<String>>(
    k: &Kit,
    label: &str,
    rows: impl IntoIterator<Item = (L, String)>,
) -> El {
    let rows = rows.into_iter().map(|(name, value)| {
        let name = text(name.into()).font(k.ty.small).color(k.c.text_muted);
        row()
            .w_full()
            .gap(8.0)
            .items_start()
            .role("listitem")
            .child(name.w(LABEL_W).py(1.0).wrap())
            .child(text(value).font(k.ty.ui).grow(1.0).wrap_anywhere())
    });
    col()
        .w_full()
        .gap(8.0)
        .role("list")
        .label(label)
        .children(rows)
}

/// Ícone grande, nome e tipo no topo da janela.
pub(super) fn title_row(
    k: &Kit,
    glyph: &'static Icon,
    color: Color,
    title: &str,
    kind: &str,
) -> El {
    let badge = row()
        .size(48.0, 48.0)
        .center()
        .radius(12.0)
        .fill(color.alpha(0.16))
        .child(icon(glyph, 28.0).color(color))
        .a11y_hidden();
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title)
                .key("property-name")
                .font(k.ty.ui_medium)
                .wrap_anywhere(),
        )
        .children((!kind.is_empty()).then(|| {
            text(kind)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap_anywhere()
        }));
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(badge)
        .child(words)
}

pub(super) fn size_with_bytes(n: u64) -> String {
    format!("{}  ({} bytes)", format_size(n), format_integer(n))
}

/// Versão e data da build, em toda janela de propriedades.
pub(super) fn build_stamp(k: &Kit) -> El {
    let small = |shown: String| {
        text(shown)
            .font(theme::TINY)
            .color(k.c.text_muted)
            .wrap_anywhere()
    };
    row()
        .w_full()
        .gap(12.0)
        .px(12.0)
        .py(8.0)
        .items_center()
        .radius(8.0)
        .fill(k.c.layer_02)
        .child(
            icon(&icons::FOLDER_FILL, 20.0)
                .color(k.c.text_accent)
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(format!(
                        "{} v{}",
                        build_info::APP_NAME,
                        build_info::APP_VERSION
                    ))
                    .font(k.ty.small_medium),
                )
                .child(small(format!(
                    "Build {} · {} · {}",
                    build_info::BUILD_DATE,
                    build_info::BUILD_PROFILE,
                    build_info::RUSTC_VERSION
                ))),
        )
}
