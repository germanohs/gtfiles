//! Uma linha da lista: ícone, nome, colunas, edição do nome e cliques.
use kit_rune::prelude::*;
use kit_rune::rune::{Icon, TextStyle};
use kit_rune::rune_kit::TableColumn;

use super::ROW_PAD;
use super::columns::{CELL_PAD, column_of};
use crate::core::models::{ExplorerItem, IconKind, SortColumn, format_integer};
use crate::gui::app::{GtApp, ToastKind};
use crate::gui::icons as I;

impl GtApp {
    pub(super) fn list_row(&self, at: usize, cols: &[TableColumn]) -> El {
        let k = self.ui.kit();
        let row_h = self.row_height();
        let st = &self.ctrl.state;
        let Some((&idx, item)) = st.visible.get(at).zip(st.visible_item(at)) else {
            return el().h(row_h);
        };
        let selected = self.selected.contains(&idx);
        let name = self.name_cell(k, at, idx, item);
        let (cells, spoken) = self.item_cells(k, item, cols, name, item.name.clone());
        let mut line = row()
            .w_full()
            .h(row_h)
            .px(ROW_PAD)
            .items_center()
            .radius(6.0)
            .role("option")
            .label(spoken)
            .a11y_selected(selected)
            .children(cells);
        line = if selected {
            line.fill(kit_rune::theme::table_style(k).selected)
        } else if self.list_blocked() {
            line.opacity(0.6)
        } else {
            line.hover(k.c.hover)
        };
        if self.cursor_row == Some(at) && !selected {
            line = line.border(1.0, k.c.border_strong);
        }
        // Pasta que pode receber os itens arrastados.
        if item.is_directory {
            line = self.drop_zone(line, k, &item.full_path);
        }
        line
    }

    /// Ícone e nome. Só este pedaço arrasta o item: à direita do nome a linha é área vazia para
    /// efeito de arrasto, como na visão de detalhes do Windows Explorer.
    fn name_cell(&self, k: &Kit, at: usize, idx: usize, item: &ExplorerItem) -> El {
        let row_h = self.row_height();
        let size = (row_h * 0.62).clamp(14.0, 34.0);
        let (glyph, color) = item_icon(k, item);
        let mut picture = el()
            .size(size, size)
            .child(icon(glyph, size).color(color))
            .a11y_hidden();
        if item.is_symlink {
            picture = picture.child(
                icon(&icon::LINK, 10.0)
                    .color(k.c.text_muted)
                    .absolute(size - 7.0, size - 9.0),
            );
        }
        let cell = row().h_full().items_center();
        if self.rename == Some(idx) {
            return cell
                .gap(8.0)
                .child(picture)
                .child(self.rename_field(k, idx));
        }
        let ink = if item.name.starts_with('.') {
            k.c.text_muted
        } else {
            k.c.text_base
        };
        // Uma quebra de linha no nome (válida no Linux) dividiria a linha em duas.
        let shown = if item.name.contains(char::is_control) {
            item.name.replace(char::is_control, "?")
        } else {
            item.name.clone()
        };
        let handle = row()
            .key("handle")
            .h_full()
            .min_w(0.0)
            .shrink()
            .pr(6.0)
            .gap(8.0)
            .items_center()
            .child(picture)
            .child(
                text(shown)
                    .font(k.ty.small)
                    .color(ink)
                    .truncate()
                    .help_when_truncated(item.name.clone()),
            );
        cell.child(self.drag_handle(handle, at))
            .children(item.content_matches.as_ref().map(|found| {
                let (fill, ink) = highlight(k);
                text(tf!(
                    "{} linhas",
                    "{} lines",
                    format_integer(found.matching_lines)
                ))
                .font(TextStyle {
                    size: 11.0,
                    ..k.ty.small
                })
                .color(ink)
                .px(6.0)
                .radius(8.0)
                .fill(fill)
            }))
    }

    /// Edição do nome na própria linha: Enter confirma, Esc ou sair do campo cancela.
    fn rename_field(&self, k: &Kit, idx: usize) -> El {
        TextInput::new(&self.rename_text)
            .label(t!("Novo nome", "New name"))
            .width(None)
            .on_edit(|s: &mut GtApp| &mut s.rename_text)
            .on_submit(move |s: &mut GtApp, _| s.confirm_rename(idx))
            .build(k)
            .key("rename")
            .on_escape(|s: &mut GtApp, _| s.leave_field())
            .on_focus_within_change(|s: &mut GtApp, within, _| {
                if !within {
                    s.rename = None;
                }
            })
            .h((self.row_height() - 4.0).min(28.0))
            .grow(1.0)
            .min_w(0.0)
    }

    /// O campo só existe na linha montada: se a rolagem a leva para fora da tela, a edição termina
    /// como em um clique fora, senão as teclas da lista ficariam presas. Devolve `true` se terminou.
    pub(super) fn drop_offscreen_rename(&mut self) -> bool {
        let Some(idx) = self.rename else {
            return false;
        };
        let (row_h, list) = (self.row_height(), &self.list);
        let row = self.ctrl.state.visible.iter().position(|&v| v == idx);
        let shown = row.is_some_and(|row| {
            let top = row as f32 * row_h - list.offset;
            top > -row_h && top < list.height
        });
        if !shown {
            self.leave_field();
        }
        !shown
    }

    fn confirm_rename(&mut self, idx: usize) {
        if self.rename.take() != Some(idx) {
            return;
        }
        self.focus = Some("list");
        let Some(item) = self.ctrl.state.all_items.get(idx) else {
            return;
        };
        let source = item.full_path.clone();
        if let Err(err) = crate::app::controller::EntryEdit::rename(&source, &self.rename_text.text)
            .and_then(|edit| self.begin_edit(edit))
        {
            self.toast(err, ToastKind::Error);
        }
    }

    /// Clique na linha `at`: um seleciona, dois abrem. O terceiro já cai na pasta aberta e só
    /// seleciona.
    pub(in crate::gui) fn click_row(&mut self, at: usize, clicks: u32, shift: bool, ctrl: bool) {
        self.nav_focus = None;
        if clicks != 2 || shift || ctrl {
            self.select_row(at, shift, ctrl);
            return;
        }
        self.select_row(at, false, false);
        if let Some(item) = self.ctrl.state.visible_item(at) {
            self.open_path(item.full_path.clone(), item.is_directory);
        }
    }
}

impl GtApp {
    /// As células de um arquivo, com `name` na coluna do nome, e o que o leitor de tela diz:
    /// `spoken` seguido das outras colunas à vista.
    pub(in crate::gui) fn item_cells(
        &self,
        k: &Kit,
        item: &ExplorerItem,
        cols: &[TableColumn],
        name: El,
        mut spoken: String,
    ) -> (Vec<El>, String) {
        let mut name = Some(name);
        let mut cells = Vec::with_capacity(cols.len());
        for column in cols {
            // A cor mais fraca não se lê sobre a linha marcada.
            let value = |value: &str| text(value).font(k.ty.small).color(k.c.text_muted);
            let shown = match column_of(column.id()) {
                SortColumn::Name => String::new(),
                SortColumn::Location => {
                    item.location_from(&self.ctrl.state.active_tab().current_path)
                }
                SortColumn::Modified => item.modified_short(),
                SortColumn::Extension if item.is_directory => t!("Pasta", "Folder").into(),
                SortColumn::Extension => item.extension_display(),
                SortColumn::Size => item.size_display(),
            };
            let cell = match column_of(column.id()) {
                SortColumn::Name => name.take().unwrap_or_else(el),
                // A última pasta fica sempre à vista: é ela que diferencia dois arquivos de mesmo
                // nome quando o caminho não cabe.
                SortColumn::Location => {
                    let last = shown.rfind(std::path::MAIN_SEPARATOR).unwrap_or(0);
                    row()
                        .items_center()
                        .child(value(&shown[..last]).truncate().shrink().min_w(0.0))
                        .child(value(&shown[last..]))
                        .clip_rounded(0.0)
                        .help(item.location())
                }
                _ => value(&shown).truncate().align(column.alignment()),
            };
            if !shown.is_empty() {
                spoken.push(' ');
                spoken.push_str(&shown);
            }
            let cell = cell.key(column.id()).px(CELL_PAD);
            let width = self.list.table.column_width(column.id());
            cells.push(column.size_el(cell, width));
        }
        (cells, spoken)
    }
}

/// Cor do ícone por tipo de arquivo (pasta amarela, PDF vermelho...), nos dois temas.
pub(in crate::gui) fn kind_color(k: &Kit, kind: IconKind) -> Color {
    let (dark, light) = match kind {
        IconKind::Folder => (0xF5B83D, 0xD69210),
        IconKind::Pdf => (0xF0646E, 0xD6404C),
        IconKind::Spreadsheet => (0x34C48E, 0x169664),
        IconKind::Image => (0xA98BF5, 0x7C4DD8),
        IconKind::Video => (0xF472B6, 0xCD3C8C),
        IconKind::Audio => (0x22D3EE, 0x0891B2),
        IconKind::Archive => (0xF59E4A, 0xCC6E14),
        IconKind::Executable => (0x94A3B8, 0x5A6880),
        IconKind::Document => (0x60A5FA, 0x2F6BDC),
    };
    Color::srgb(if k.dark { dark } else { light })
}

/// Ícone e cor de um item da lista (refina por extensão: código, CSV, documentos).
pub(in crate::gui) fn item_icon(k: &Kit, item: &ExplorerItem) -> (&'static Icon, Color) {
    if item.is_directory {
        return (&I::FOLDER_FILL, kind_color(k, IconKind::Folder));
    }
    let shade = |dark, light| Color::srgb(if k.dark { dark } else { light });
    match item.extension.as_str() {
        "RS" => (&I::FILE_RS_FILL, shade(0xF78C50, 0xC85A1E)),
        "PY" | "JS" | "TS" | "C" | "H" | "CPP" | "HPP" | "CS" | "GO" | "JAVA" | "KT" | "LUA"
        | "RB" | "PHP" | "HTML" | "CSS" | "JSON" | "TOML" | "YAML" | "YML" | "XML" | "SQL"
        | "P" | "W" | "I" | "CLS" => (&I::FILE_CODE_FILL, shade(0x2DD4BF, 0x0D9488)),
        "CSV" => (&I::FILE_CSV_FILL, kind_color(k, IconKind::Spreadsheet)),
        "DOC" | "DOCX" | "ODT" | "RTF" => (&I::FILE_DOC_FILL, kind_color(k, IconKind::Document)),
        _ => {
            let kind = item.icon_kind();
            let glyph = match kind {
                IconKind::Folder => &I::FOLDER_FILL,
                IconKind::Image => &I::FILE_IMAGE_FILL,
                IconKind::Video => &I::FILE_VIDEO_FILL,
                IconKind::Audio => &I::FILE_AUDIO_FILL,
                IconKind::Archive => &I::FILE_ZIP_FILL,
                IconKind::Executable => &I::TERMINAL_WINDOW_FILL,
                IconKind::Pdf => &I::FILE_PDF_FILL,
                IconKind::Spreadsheet => &I::FILE_XLS_FILL,
                IconKind::Document => &I::FILE_TEXT_FILL,
            };
            (glyph, kind_color(k, kind))
        }
    }
}

/// Fundo e letra do realce de ocorrência na pesquisa.
pub(in crate::gui) fn highlight(k: &Kit) -> (Color, Color) {
    if k.dark {
        (Color::srgb(0xFFC43D).alpha(0.24), Color::srgb(0xFFD666))
    } else {
        (Color::srgb(0xFFECAA), Color::srgb(0x784600))
    }
}
