//! Painel de detalhes: prévia e dados do item selecionado, da seleção múltipla ou da pasta atual.
mod preview;
#[cfg(test)]
pub(super) mod tests;

use std::time::{Duration, Instant};

use kit_rune::prelude::*;
use kit_rune::rune::{Icon, Image, ScrollSpec, SurfaceFit, TextStyle, WakeKey};
use kit_rune::rune_kit::ScrollBar;

use self::preview::{Content, ItemPreview, Kind};
use super::app::GtApp;
use super::filelist::{item_icon, kind_color};
use super::icons;
use crate::build_info;
use crate::core::models::{
    ExplorerItem, IconKind, folder_display_name, format_datetime_full, format_integer, format_size,
};

/// Altura reservada à imagem, para nada pular de lugar quando ela chega.
const IMAGE_H: f32 = 180.0;

/// O que o painel guarda entre um quadro e outro.
#[derive(Default)]
pub struct DetailsState {
    preview: Option<ItemPreview>,
}

impl GtApp {
    /// Pede e recebe a prévia do item selecionado. Devolve `true` se algo mudou.
    pub(super) fn poll_details(&mut self, tx: &mut Tx) -> bool {
        // O diálogo "Abrir com" não tem um `poll` próprio.
        let apps = self.poll_open_with();
        let mut item = None;
        if self.details_visible() && self.selected.len() == 1 {
            item = self
                .selected
                .first()
                .and_then(|&i| self.ctrl.state.all_items.get(i));
        }
        if item.is_none() && self.reloading_item().is_some() {
            return apps;
        }
        let version = self.ctrl.state.load_version;
        let now = Instant::now();
        let ready = ItemPreview::update(&mut self.details.preview, &self.waker, version, item, now);
        if let Some(wait) = self
            .details
            .preview
            .as_ref()
            .and_then(|preview| preview.remaining(now))
        {
            tx.wake_after_key(WakeKey::new(6), wait + Duration::from_millis(1));
        }
        apps || ready
    }

    /// O item da prévia enquanto a pasta dele é relida: a lista fica vazia, e ele volta a ser
    /// selecionado no fim.
    fn reloading_item(&self) -> Option<&ExplorerItem> {
        let item = &self.details.preview.as_ref()?.item;
        let returns = self.ctrl.state.is_loading && self.reselect.contains(&item.full_path);
        returns.then_some(item)
    }

    pub(super) fn details_panel(&self, k: &Kit) -> El {
        let count = self.selected.len();
        let shown = match self.selection().next() {
            Some(item) if count == 1 => self.item_details(k, item),
            _ if count > 1 => self.selection_details(k, count),
            _ => match self.reloading_item() {
                Some(item) => self.item_details(k, item),
                None => self.folder_details(k),
            },
        };
        let version = text(format!("GT Files {}", build_info::version_line()))
            .font(kit_rune::theme::TINY)
            .color(k.c.text_faint)
            .wrap();
        let body = col()
            .key("details-scroll")
            .w_full()
            .h_full()
            .px(16.0)
            .py(16.0)
            .gap(16.0)
            .children(shown)
            .child(divider(k))
            .child(version)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .scroll_bar_styled(kit_rune::theme::scroll_bar(k));
        col()
            .key("details")
            .role("region")
            .label(t!("Detalhes", "Details"))
            .w_full()
            .h_full()
            .child(body)
    }

    fn item_details(&self, k: &Kit, item: &ExplorerItem) -> Vec<El> {
        let result = self.details.preview.as_ref().and_then(ItemPreview::result);
        let data = result.and_then(Result::ok);
        let content = data.and_then(|data| data.content.as_ref());
        let problem = match (result, content) {
            (Some(Err(error)), _) => Some(error),
            (_, Some(Content::Unavailable(error))) => Some(error.as_str()),
            _ => None,
        };
        let (glyph, color) = item_icon(k, item);
        let picture = match content {
            Some(Content::Image(image)) => image_box(image),
            // Enquanto a imagem não chega, o ícone fica no meio do espaço dela.
            _ if preview::kind_of(item) == Some(Kind::Image) && problem.is_none() => row()
                .w_full()
                .h(IMAGE_H)
                .center()
                .child(badge(glyph, color)),
            _ => badge(glyph, color),
        };
        let mut facts = Vec::new();
        if !item.is_directory {
            let size = format!(
                "{} ({} bytes)",
                format_size(item.size),
                format_integer(item.size)
            );
            facts.push((t!("Tamanho", "Size"), size));
        }
        facts.push((t!("Modificado", "Modified"), item.modified_full()));
        facts.push((t!("Criado", "Created"), item.created_full()));
        if item.accessed.is_some() {
            facts.push((
                t!("Acessado", "Accessed"),
                format_datetime_full(item.accessed),
            ));
        }
        facts.push((t!("Local", "Location"), item.location()));
        if let Some(target) = data.and_then(|data| data.target.clone()) {
            facts.push((t!("Aponta para", "Points to"), target));
        }
        if let Some(found) = &item.content_matches {
            let lines = format_integer(found.matching_lines);
            facts.push((
                t!("Ocorrências", "Matches"),
                tf!("{} linha(s)", "{} line(s)", lines),
            ));
        }
        let mut shown = vec![
            heading(k, picture, &item.name, Some(&item.type_label())),
            item_buttons(k, item.is_directory),
            divider(k),
            fact_list(k, facts),
        ];
        shown.extend(problem.map(|error| {
            text(error)
                .font(k.ty.small)
                .color(k.c.warning.fg)
                .wrap_anywhere()
        }));
        if let Some(Content::Text(content)) = content {
            shown.push(text_box(k, content));
        }
        shown
    }

    fn selection_details(&self, k: &Kit, count: usize) -> Vec<El> {
        let (dirs, bytes) = self.selection_totals();
        let title = tf!(
            "{} itens selecionados",
            "{} items selected",
            format_integer(count as u64)
        );
        let total = Button::new(t!("Calcular total", "Calculate total"))
            .icon(&icon::INFO)
            .help(t!(
                "Abre as Propriedades com o cálculo completo",
                "Opens Properties with the full calculation"
            ))
            .on_press(|s: &mut GtApp| s.open_properties(s.selected_paths()))
            .build(k)
            .key("details-properties")
            .keyboard_focus_only();
        vec![
            heading(k, badge(&icons::STACK, k.c.text_accent), &title, None),
            row().w_full().justify_center().child(total),
            divider(k),
            fact_list(
                k,
                vec![
                    (t!("Pastas", "Folders"), format_integer(dirs as u64)),
                    (
                        t!("Arquivos", "Files"),
                        format_integer(count.saturating_sub(dirs) as u64),
                    ),
                    (
                        t!("Tamanho", "Size"),
                        tf!(
                            "{} (sem subpastas)",
                            "{} (without subfolders)",
                            format_size(bytes)
                        ),
                    ),
                ],
            ),
        ]
    }

    /// Nada selecionado: resumo da pasta atual.
    fn folder_details(&self, k: &Kit) -> Vec<El> {
        let st = &self.ctrl.state;
        let folder = &st.active_tab().current_path;
        let picture = badge(&icons::FOLDER_FILL, kind_color(k, IconKind::Folder));
        let kind = t!("Pasta atual", "Current folder");
        let hint = t!(
            "Selecione um item para ver detalhes. Alt+Enter abre Propriedades com o cálculo completo em paralelo.",
            "Select an item to see its details. Alt+Enter opens Properties with the full parallel calculation."
        );
        vec![
            heading(k, picture, &folder_display_name(folder), Some(kind)),
            divider(k),
            fact_list(
                k,
                vec![
                    (t!("Caminho", "Path"), folder.to_string_lossy().into_owned()),
                    (t!("Pastas", "Folders"), format_integer(st.dir_count as u64)),
                    (
                        t!("Arquivos", "Files"),
                        format_integer(st.file_count as u64),
                    ),
                    (
                        t!("Tamanho", "Size"),
                        tf!(
                            "{} (nível atual)",
                            "{} (current level)",
                            format_size(st.visible_bytes)
                        ),
                    ),
                ],
            ),
            text(hint).font(k.ty.small).color(k.c.text_muted).wrap(),
        ]
    }
}

fn divider(k: &Kit) -> El {
    el().w_full().h(1.0).fill(k.c.border_muted).a11y_hidden()
}

/// Imagem ou ícone grande com o nome e, quando houver, o tipo.
fn heading(k: &Kit, picture: El, title: &str, kind: Option<&str>) -> El {
    col()
        .w_full()
        .items_center()
        .gap(4.0)
        .child(picture.mb(8.0))
        .child(
            text(title)
                .role("heading")
                .font(kit_rune::theme::HEADING)
                .align(Align::Center)
                .wrap_anywhere()
                .selectable(true),
        )
        .children(kind.map(|kind| {
            text(kind)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .align(Align::Center)
                .wrap()
        }))
}

fn badge(glyph: &'static Icon, color: Color) -> El {
    row()
        .size(72.0, 72.0)
        .center()
        .radius(16.0)
        .fill(color.alpha(0.14))
        .child(icon(glyph, 40.0).color(color))
        .a11y_hidden()
}

/// A imagem inteira, sem ampliar as pequenas.
fn image_box(image: &Image) -> El {
    let [w, h] = image.size().unwrap_or_default().map(|side| side as f32);
    row().w_full().h(IMAGE_H).center().child(
        el().key("details-image")
            .role("img")
            .label(t!("Prévia", "Preview"))
            .w_full()
            .max_w(w)
            .h(h.min(IMAGE_H))
            .radius(4.0)
            .pixels_fit(image.pixels(), SurfaceFit::Fit),
    )
}

fn item_buttons(k: &Kit, is_directory: bool) -> El {
    let glyph = if is_directory {
        &icon::FOLDER_OPEN
    } else {
        &icons::ARROW_SQUARE_OUT
    };
    row()
        .w_full()
        .gaps(8.0, 8.0)
        .flex_wrap()
        .justify_center()
        .child(
            Button::new(t!("Abrir", "Open"))
                .icon(glyph)
                .on_press(|s: &mut GtApp| s.open_selected())
                .build(k)
                .key("details-open")
                .keyboard_focus_only(),
        )
        .child(
            Button::new(t!("Propriedades", "Properties"))
                .icon(&icon::INFO)
                .on_press(|s: &mut GtApp| s.open_properties(s.selected_paths()))
                .build(k)
                .key("details-properties")
                .keyboard_focus_only(),
        )
}

/// O rótulo em cima do valor deixa a largura toda para caminhos e datas.
fn fact_list(k: &Kit, facts: Vec<(&'static str, String)>) -> El {
    col()
        .key("details-facts")
        .role("description-list")
        .w_full()
        .gap(8.0)
        .children(facts.into_iter().map(|(label, value)| {
            col()
                .w_full()
                .child(
                    text(label)
                        .role("term")
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                )
                .child(
                    text(value)
                        .role("definition")
                        .font(k.ty.small)
                        .wrap_anywhere()
                        .selectable(true),
                )
        }))
}

fn text_box(k: &Kit, content: &str) -> El {
    let code = TextStyle {
        size: 12.0,
        ..k.ty.mono
    };
    col()
        .key("details-text")
        .w_full()
        .gap(8.0)
        .child(
            text(t!("Prévia", "Preview"))
                .role("heading")
                .font(kit_rune::theme::HEADING),
        )
        .child(
            col()
                .w_full()
                .px(8.0)
                .py(8.0)
                .radius(8.0)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_base)
                .child(
                    text(content)
                        .font(code.lh(16.0))
                        .color(k.c.text_muted)
                        .wrap_anywhere()
                        .selectable(true),
                ),
        )
}
