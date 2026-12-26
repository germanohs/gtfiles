//! Resultados da pesquisa: situação, exportação e lista virtualizada.
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kit_rune::prelude::*;
use kit_rune::rune::{Icon, Key, KeyEvent, Mods, PointerPress, Span, TextStyle, rich};
use kit_rune::rune_kit::{ControlSize, MenuItem, ScrollBar, Spinner, TableColumn, context_menu};

use crate::core::models::{
    ContentMatchLine, ExplorerItem, PARALLEL_SORT_THRESHOLD, format_integer,
};
use crate::core::search_results::{MAX_DISPLAY_BYTES, ResultRow, visit_ftf_line_segments};
use crate::gui::app::GtApp;
use crate::gui::controls::quiet;
use crate::gui::desktop::DialogPurpose;
use crate::gui::filelist::{fixed_rows, highlight, item_icon};
use crate::gui::icons;
use crate::gui::pages::Page;

const RESULT_ROW_H: f32 = 24.0;
const RESULTS_PAD: f32 = 4.0;
/// Margem das linhas, a mesma do cabeçalho de colunas.
const ROW_PAD: f32 = 8.0;

fn row_key(row: usize) -> String {
    #[cfg(test)]
    crate::gui::filelist::KEY_COUNT.with(|n| n.set(n.get() + 1));
    format!("r{row}")
}

impl GtApp {
    /// O cartão dos resultados, na altura que receber.
    pub(super) fn search_results(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> El {
        let st = &self.ctrl.state;
        let asked = st.active_tab().active_search_request.is_some();
        let title = text(t!("Resultados", "Results"))
            .role("heading")
            .font(kit_rune::theme::HEADING);
        let ordering = self.adv_search.sorting.as_ref().map(|_| {
            text(t!("Ordenando…", "Sorting…"))
                .key("sorting")
                .role("status")
                .font(k.ty.small)
                .color(k.c.text_muted)
        });
        let mut head = col().w_full().px(16.0).py(12.0).gap(8.0).child(
            row()
                .gap(12.0)
                .items_center()
                .child(title)
                .children(ordering),
        );
        // Antes da primeira pesquisa o status ainda é o da pasta aberta no Explorador.
        if asked {
            head = head
                .child(
                    text(st.status.as_str())
                        .role("status")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap(),
                )
                .children(st.is_searching.then(|| self.search_progress(k)))
                .child(self.result_buttons(k));
        }
        panel(k)
            .key("results")
            .clip_rounded(12.0)
            .child(head)
            .child(
                col()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
                    .child(self.result_body(k, asked, width, layer)),
            )
    }

    /// O botão de parar e o que o status não conta.
    fn search_progress(&self, k: &Kit) -> El {
        let skipped = self.ctrl.state.search_progress.as_ref().map(|progress| {
            text(tf!(
                "{} binários ignorados",
                "{} binary files skipped",
                format_integer(progress.skipped_binary)
            ))
            .font(k.ty.small)
            .color(k.c.text_muted)
        });
        row()
            .key("progress")
            .w_full()
            .gaps(8.0, 12.0)
            .flex_wrap()
            .items_center()
            .child(
                Button::new(t!("Parar", "Stop"))
                    .icon(&icon::STOP)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut GtApp| s.ctrl.cancel_search())
                    .build(k)
                    .key("search-stop"),
            )
            .children(skipped)
    }

    fn result_buttons(&self, k: &Kit) -> El {
        let none = self.ctrl.state.visible.is_empty();
        let export = |key: &'static str, label: &str, include_lines| {
            Button::new(label)
                .icon(&icon::EXPORT)
                .control_size(ControlSize::Small)
                .disabled(none)
                .on_press(move |s: &mut GtApp| s.export_results(include_lines))
                .build(k)
                .key(key)
        };
        row()
            .key("actions")
            .w_full()
            .gaps(8.0, 8.0)
            .flex_wrap()
            .child(export(
                "export-lines",
                t!("Exportar com linhas…", "Export with lines…"),
                true,
            ))
            .child(export(
                "export-paths",
                t!("Exportar caminhos…", "Export paths…"),
                false,
            ))
            .child(
                Button::new(t!("Mostrar no Explorador", "Show in Explorer"))
                    .icon(&icon::FOLDER_OPEN)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut GtApp| s.page = Page::Explorer)
                    .build(k)
                    .key("show-results"),
            )
            .child(
                quiet(&icon::X, t!("Sair da pesquisa", "Exit search"))
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut GtApp| s.exit_search())
                    .build(k)
                    .key("exit-search"),
            )
    }

    fn export_results(&self, include_lines: bool) {
        let (title, file) = if include_lines {
            (
                t!("Exportar resultados", "Export results"),
                t!("Resultado_pesquisa.txt", "Search_results.txt"),
            )
        } else {
            (
                t!("Exportar lista de arquivos", "Export file list"),
                t!("Arquivos_encontrados.txt", "Files_found.txt"),
            )
        };
        let suggested = self.ctrl.state.active_tab().current_path.join(file);
        let purpose = self.results_to_export(include_lines);
        self.dialogs
            .save_file(&self.waker, title, &suggested, purpose);
    }

    /// A lista deste momento: com o diálogo aberto dá para sair da pesquisa ou mudar de pasta.
    pub(super) fn results_to_export(&self, include_lines: bool) -> DialogPurpose {
        let st = &self.ctrl.state;
        DialogPurpose::ExportResults {
            items: st.all_items.clone(),
            files: st.result_rows.files().collect(),
            include_lines,
        }
    }

    /// A lista ou o motivo de ela não aparecer.
    fn result_body(&self, k: &Kit, asked: bool, width: f32, layer: &mut Vec<El>) -> El {
        let st = &self.ctrl.state;
        let blank = |glyph: &'static Icon, title: &str, hint: &str| {
            empty(k, glyph, title, hint).w_full().grow(1.0)
        };
        if !asked {
            return blank(
                &icon::MAGNIFYING_GLASS,
                t!("Nenhuma pesquisa ainda", "No search yet"),
                t!(
                    "Preencha os critérios e clique em Pesquisar.",
                    "Fill in the criteria and click Search."
                ),
            );
        }
        if !st.result_rows.is_empty() {
            return self.result_list(k, width, layer);
        }
        if st.is_searching {
            return col()
                .w_full()
                .h_full()
                .center()
                .gap(12.0)
                .child(Spinner::new().size(32.0).color(k.c.text_accent).build(k))
                .child(text(t!("Pesquisando…", "Searching…")).font(k.ty.ui_medium));
        }
        // Sem resultado guardado, a pesquisa falhou: o motivo está no status.
        if st.last_search_result.is_none() {
            return blank(
                &icon::WARNING_CIRCLE,
                t!("A pesquisa não terminou", "The search did not finish"),
                &st.status,
            );
        }
        blank(
            &icon::MAGNIFYING_GLASS,
            t!("Nenhum resultado", "No results"),
            t!(
                "Mude os critérios e pesquise de novo.",
                "Change the criteria and search again."
            ),
        )
    }

    /// Os arquivos em colunas, cada um seguido das linhas encontradas nele.
    fn result_list(&self, k: &Kit, width: f32, layer: &mut Vec<El>) -> El {
        let st = &self.ctrl.state;
        let table = self.list_table(width);
        let cols: Rc<[TableColumn]> = table.visible_columns(self).into();
        let rows = fixed_rows(
            col()
                .key("rows")
                .w_full()
                .py(RESULTS_PAD)
                .selection_group(true),
            st.result_rows.len(),
            RESULT_ROW_H,
            st.load_version,
            |_, row| row_key(row),
            move |s, row| s.result_row(row, width, &cols),
        );
        let bar = kit_rune::theme::scroll_bar(k);
        // Cada pesquisa começa no topo. Ao ordenar uma lista grande, o
        // deslocamento volta a zero sem descartar o índice de blocos.
        let list = col()
            .key(self.results_scroll_key())
            .w_full()
            .h_full()
            .scroll_xy()
            .child(rows)
            .on_scroll_offset_state(|s: &mut GtApp, pos, tx| {
                s.adv_search.viewport = (pos.offset[1], pos.viewport[1]);
                tx.live_only();
            })
            .scroll_bars_xy_styled(bar, bar.horizontal());
        let area = el()
            .key("results-list")
            .role("listbox")
            .label(t!("Arquivos encontrados", "Files found"))
            .focusable(true)
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .on_key(GtApp::result_key)
            .active_descendant(self.current_result().map(row_key).unwrap_or_default())
            .w_full()
            .h_full()
            .child(list);
        let item = |glyph: &'static Icon, label: &str, act: fn(&mut GtApp, PathBuf, &mut Tx)| {
            MenuItem::new(label)
                .icon(glyph)
                .on_select_tx(move |s: &mut GtApp, tx| {
                    if let Some((file, _)) = s.adv_search.menu.take() {
                        act(s, file, tx);
                    }
                })
        };
        let at = self.adv_search.menu.as_ref().map(|(_, at)| *at);
        let list = context_menu("results-menu", area, at)
            .item(item(
                &icon::FILE,
                t!("Abrir arquivo", "Open file"),
                |s, file, _| s.open_path(file, false),
            ))
            .item(item(
                &icon::FOLDER_OPEN,
                t!("Abrir pasta do arquivo", "Open containing folder"),
                |s, file, _| s.show_in_folder(file),
            ))
            .item(item(
                &icon::COPY,
                t!("Copiar arquivo", "Copy file"),
                |s, file, _| s.put_paths_on_clipboard(vec![file], false),
            ))
            .item(item(
                &icons::DUPLICATE,
                t!("Duplicar", "Duplicate"),
                |s, file, _| s.duplicate(vec![file]),
            ))
            .item(item(
                &icons::CLIPBOARD_TEXT,
                t!("Copiar caminho", "Copy path"),
                |s, file, tx| s.copy_path_text(tx, &[file]),
            ))
            .on_close(|s: &mut GtApp| s.adv_search.menu = None)
            .build(k, layer)
            .grow(1.0)
            .min_h(0.0);
        let page = col()
            .w_full()
            .h_full()
            .child(self.list_header(k, table, GtApp::sort_results))
            .child(list);
        // O menu dos títulos.
        self.with_menu(page, k, layer)
    }

    fn result_at(&self, row: usize) -> Option<ResultRow<'_>> {
        let st = &self.ctrl.state;
        st.result_rows.window(&st.all_items, row..row + 1).next()
    }

    fn result_row(&self, row: usize, width: f32, cols: &[TableColumn]) -> El {
        let k = self.ui.kit();
        match self.result_at(row) {
            Some(ResultRow::Header(item)) => {
                let line = self.file_row(k, row, item, (width, cols));
                if let Some((pos, count)) = self.ctrl.state.result_rows.file_position(row) {
                    line.position_in_set(pos, count)
                } else {
                    line
                }
            }
            Some(ResultRow::Line(line)) => match_line(k, line),
            Some(ResultRow::Blank) | None => el().w_full().h(RESULT_ROW_H),
        }
    }

    /// O arquivo encontrado nas colunas à vista, com a contagem de linhas, o arrasto e o menu.
    fn file_row(
        &self,
        k: &Kit,
        at: usize,
        item: &ExplorerItem,
        (width, cols): (f32, &[TableColumn]),
    ) -> El {
        let selected = self.current_result() == Some(at);
        let lines = item
            .content_matches
            .as_ref()
            .map_or(0, |found| found.matching_lines);
        let count = (lines > 0).then(|| match lines {
            1 => t!("1 linha", "1 line").to_owned(),
            _ => tf!("{} linhas", "{} lines", format_integer(lines)),
        });
        let mut spoken = item.name.clone();
        if let Some(count) = &count {
            spoken.push(' ');
            spoken.push_str(count);
        }
        let count = count.map(|count| {
            // Opaca, para continuar legível sobre a linha marcada.
            let badge = k.c.warning;
            let font = TextStyle {
                size: 11.0,
                ..k.ty.small
            };
            text(count)
                .font(font)
                .color(badge.fg)
                .px(6.0)
                .radius(8.0)
                .fill(badge.bg)
        });
        let (glyph, color) = item_icon(k, item);
        let name = row()
            .h_full()
            .gap(8.0)
            .items_center()
            .child(icon(glyph, 16.0).color(color).a11y_hidden())
            .child(
                text(item.name.replace(char::is_control, "?"))
                    .font(k.ty.small_medium)
                    .truncate()
                    .shrink()
                    .help_when_truncated(item.name.clone()),
            )
            .children(count);
        let (cells, spoken) = self.item_cells(k, item, cols, name, spoken);
        // As linhas de texto rolam para o lado; as colunas ficam embaixo dos títulos.
        let columns = row()
            .w(width)
            .h_full()
            .px(ROW_PAD)
            .items_center()
            .sticky_left(0.0)
            .children(cells);
        let [dragged, opened, target] = [(); 3].map(|()| item.full_path.clone());
        let line = row()
            .w_full()
            .h(RESULT_ROW_H)
            .role("option")
            .label(spoken)
            .a11y_selected(selected)
            .child(columns)
            .on_background_press(move |s: &mut GtApp, tx: &mut Tx| {
                s.mark_result(at);
                if tx.press_clicks() == 2 {
                    s.open_path(opened.clone(), false);
                }
            })
            .on_secondary_press(move |s: &mut GtApp, point: PointerPress, _| {
                s.mark_result(at);
                s.adv_search.menu = Some((target.clone(), point));
            });
        let line = self.drag_source(line, move |_| vec![dragged.clone()], |_| {});
        if selected {
            line.fill(kit_rune::theme::table_style(k).selected)
        } else {
            line.hover(k.c.hover)
        }
    }

    pub(super) fn mark_result(&mut self, row: usize) {
        self.adv_search.current = Some((self.ctrl.state.load_version, row));
    }

    /// A linha do arquivo marcado, se ela ainda é da pesquisa que está na tela.
    pub(super) fn current_result(&self) -> Option<usize> {
        let (version, row) = self.adv_search.current?;
        (version == self.ctrl.state.load_version).then_some(row)
    }

    /// O arquivo vizinho do marcado, pulando as linhas de texto.
    fn result_beside(&self, down: bool) -> Option<usize> {
        let rows = &self.ctrl.state.result_rows;
        match self.current_result() {
            None => (!rows.is_empty()).then_some(0),
            Some(at) => rows.adjacent_header(at, down),
        }
    }

    pub(super) fn results_scroll_key(&self) -> String {
        let st = &self.ctrl.state;
        if st.visible.len() > PARALLEL_SORT_THRESHOLD {
            format!("results-scroll-{}", st.load_version)
        } else {
            format!("results-scroll-{}-{:?}", st.load_version, st.result_order)
        }
    }

    /// Setas passam de um arquivo ao outro e Enter abre o marcado.
    fn result_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if ev.mods != Mods::NONE {
            return false;
        }
        match ev.key {
            Key::Down | Key::Up => {
                if let Some(row) = self.result_beside(ev.key == Key::Down) {
                    self.mark_result(row);
                    // O cabeçalho pode estar em um bloco ainda sem linhas montadas.
                    let (offset, height) = self.adv_search.viewport;
                    let top = f64::from(RESULTS_PAD) + row as f64 * f64::from(RESULT_ROW_H);
                    let bottom = top + f64::from(RESULT_ROW_H);
                    if height <= 0.0 || top < f64::from(offset) {
                        tx.scroll_to_y_f64(self.results_scroll_key(), top);
                    } else if bottom > f64::from(offset + height) {
                        tx.scroll_to_y_f64(self.results_scroll_key(), bottom - f64::from(height));
                    }
                }
            }
            Key::Enter => {
                let file = self.current_result().and_then(|row| self.result_at(row));
                if let Some(ResultRow::Header(item)) = file {
                    let path = item.full_path.clone();
                    self.open_path(path, false);
                }
            }
            _ => return false,
        }
        true
    }

    /// Abre a pasta já com o arquivo selecionado e visível.
    fn show_in_folder(&mut self, file: PathBuf) {
        let Some(folder) = file.parent().map(Path::to_path_buf) else {
            return;
        };
        self.page = Page::Explorer;
        if self.navigate(folder) {
            self.reselect = vec![file];
        }
    }
}

/// Uma linha com ocorrências, com os trechos encontrados em destaque.
fn match_line(k: &Kit, line: &ContentMatchLine) -> El {
    let (fill, ink) = highlight(k);
    // Só o trecho que aparece é copiado: a linha do arquivo pode ter vários megabytes.
    let mut shown = String::with_capacity(line.text.len().min(MAX_DISPLAY_BYTES) + 40);
    let mut spans = Vec::with_capacity(line.matches.len().min(8));
    visit_ftf_line_segments(
        line.line_number,
        &line.text,
        &line.matches,
        |part, highlighted| {
            let start = shown.len();
            shown.push_str(part);
            if highlighted {
                let mut span = Span::new(start, shown.len()).color(ink);
                span.bg = Some(fill);
                spans.push(span);
            }
        },
    );
    row()
        .w_full()
        .h(RESULT_ROW_H)
        .px(16.0)
        .items_center()
        .child(
            rich(shown, spans)
                .font(k.ty.mono)
                .color(k.c.text_muted)
                .selectable(true),
        )
}
