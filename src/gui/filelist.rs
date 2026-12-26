//! Lista de arquivos virtualizada: só as linhas visíveis são montadas (milhões de itens sem custo).
mod band;
mod columns;
mod empty;
mod row;

use std::rc::Rc;
use std::sync::Arc;

use kit_rune::prelude::*;
use kit_rune::rune::{GrowthSpec, ScrollSpec};
use kit_rune::rune_kit::{ScrollBar, TableColumn, TableState};

pub use self::band::Band;
pub(super) use self::row::{highlight, item_icon, kind_color};
use super::app::{GtApp, ToastKind};
use super::sorting::Sorting;
use crate::core::models::{PARALLEL_SORT_THRESHOLD, SortColumn, sort_indices};
use crate::core::settings::ExplorerSettings;

/// Altura do cabeçalho de colunas.
const HEADER_H: f32 = 32.0;
/// Margem da linha até a borda da lista e folga interna da linha.
const ROW_PAD: f32 = 8.0;

/// O que se sabe da lista desenhada.
pub struct ListView {
    /// Ordem, larguras e seta do cabeçalho.
    pub(super) table: TableState,
    /// O título que as setas marcaram no cabeçalho.
    heading: SortColumn,
    pub(super) offset: f32,
    pub(super) height: f32,
    /// Quanto a lista anda por vez com um arrasto junto à borda.
    pub(super) drag_scroll: f32,
    /// Muda quando as linhas mudam. A cópia de `visible` garante um ponteiro novo a cada mudança.
    revision: u64,
    shown: Arc<Vec<usize>>,
    pub(super) sorting: Option<Sorting<Vec<usize>>>,
}

impl ListView {
    pub(super) fn new(settings: &ExplorerSettings) -> Self {
        Self {
            table: columns::saved_table(settings),
            heading: SortColumn::Name,
            offset: 0.0,
            height: 0.0,
            drag_scroll: 0.0,
            revision: 0,
            shown: Arc::default(),
            sorting: None,
        }
    }
}

impl GtApp {
    pub(super) fn row_height(&self) -> f32 {
        (self.ctrl.state.settings.file_row_height as f32).clamp(20.0, 72.0) + 4.0
    }

    /// Os itens vieram de uma pesquisa, então podem estar em pastas diferentes.
    fn listing_results(&self) -> bool {
        let tab = self.ctrl.state.active_tab();
        tab.active_search_request.is_some()
            || (self.ctrl.state.settings.search_subfolders && !tab.search_text.trim().is_empty())
    }

    /// A lista com o cabeçalho, para uma área de `width` pontos.
    pub(super) fn file_list(&self, k: &Kit, width: f32) -> El {
        let table = self.list_table(width);
        let body = if self.ctrl.state.visible.is_empty() {
            self.empty_state(k)
        } else {
            self.rows(k, table.visible_columns(self).into())
        };
        let area = el()
            .key("list")
            .role("listbox")
            .label(t!("Arquivos", "Files"))
            .focusable(true)
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .clip_rounded(0.0)
            .on_drag(GtApp::list_pointer)
            .on_secondary_press_local(GtApp::list_menu)
            .child(body)
            .children(self.band_box(k));
        col()
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .child(self.list_header(k, table, GtApp::sort_by))
            .child(self.scrolls_while_dragging(area))
    }

    fn rows(&self, k: &Kit, cols: Rc<[TableColumn]>) -> El {
        let count = self.ctrl.state.visible.len();
        let rows = fixed_rows(
            col().key("rows").w_full(),
            count,
            self.row_height(),
            self.list.revision,
            |s, row| row_key(s.ctrl.state.visible.get(row).copied().unwrap_or(usize::MAX)),
            move |s, row| s.list_row(row, &cols).position_in_set(row + 1, count),
        )
        // Sem isto a lista iria atrás da linha do topo quando a ordem muda: ao clicar em uma
        // coluna ou quando a prévia de uma pasta grande, na ordem do disco, é ordenada.
        .no_scroll_anchor();
        col()
            .key("list-scroll")
            .w_full()
            .h_full()
            .child(rows)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_scroll_offset_state(|s: &mut GtApp, pos, tx| {
                s.list.offset = pos.offset[1];
                s.list.height = pos.viewport[1];
                s.remember_offset();
                // Só o retângulo de seleção e o nome em edição dependem da rolagem; o resto da
                // tela continua igual.
                if !s.stretch_band() && !s.drop_offscreen_rename() {
                    tx.live_only();
                }
            })
            .scroll_bar_styled(kit_rune::theme::scroll_bar(k))
    }

    pub(super) fn sort_by(&mut self, column: SortColumn) {
        if self.ctrl.state.visible.len() > PARALLEL_SORT_THRESHOLD {
            Sorting::click(
                &mut self.list.sorting,
                &self.ctrl,
                &self.waker,
                self.ctrl.sort_order(),
                column,
                |items, visible, _, (column, ascending)| {
                    let mut rows = visible.to_vec();
                    sort_indices(items, &mut rows, column, ascending);
                    rows
                },
            );
        } else {
            self.list.sorting = None;
            self.reorder_list(|s| s.ctrl.toggle_sort(column));
        }
    }

    fn poll_list_sort(&mut self) -> bool {
        let Some(sort) = &self.list.sorting else {
            return false;
        };
        if !sort.same_list(&self.ctrl) {
            self.list.sorting = None;
            return true;
        }
        // Não deslocar os alvos de um arrasto ou uma edição em andamento.
        if self.drag.is_some() || self.band.is_some() || self.rename.is_some() {
            return false;
        }
        match Sorting::poll(
            &mut self.list.sorting,
            &self.ctrl,
            &self.waker,
            self.ctrl.sort_order(),
        ) {
            Some(Ok(((column, ascending), rows))) => self.reorder_list(|s| {
                let tab = s.ctrl.state.active_tab_mut();
                tab.sort_column = column;
                tab.sort_ascending = ascending;
                s.ctrl.state.visible = Arc::new(rows);
            }),
            Some(Err(message)) => self.toast(message, ToastKind::Error),
            None => {}
        }
        self.list.sorting.is_none()
    }

    fn reorder_list(&mut self, change: impl FnOnce(&mut Self)) {
        // As linhas trocam de lugar: cursor e âncora (Shift) seguem os itens.
        let item_at = |row: Option<usize>, v: &[usize]| row.and_then(|r| v.get(r).copied());
        let cursor = item_at(self.cursor_row, &self.ctrl.state.visible);
        let anchor = item_at(self.anchor_row, &self.ctrl.state.visible);
        change(self);
        let visible = &self.ctrl.state.visible;
        let row_of = |item: Option<usize>| item.and_then(|i| visible.iter().position(|&v| v == i));
        self.cursor_row = row_of(cursor);
        self.anchor_row = row_of(anchor);
        // Quem ordena quer ver os primeiros.
        self.scroll_to_row = Some(0);
    }

    /// Depois de cada evento: nota a troca das linhas e atende os pedidos de rolagem.
    pub(super) fn sync_list(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.poll_list_sort();
        changed |= self.sync_sort_mark();
        if !Arc::ptr_eq(&self.list.shown, &self.ctrl.state.visible) {
            changed = true;
            self.list.shown = Arc::clone(&self.ctrl.state.visible);
            self.list.revision += 1;
        }
        let mut target = None;
        // Com a lista ainda vazia não há o que rolar: o pedido espera os itens da pasta.
        if !self.ctrl.state.visible.is_empty()
            && let Some(row) = self.scroll_to_row.take()
        {
            let (offset, height, row_h) = (self.list.offset, self.list.height, self.row_height());
            let top = row as f32 * row_h;
            let bottom = top + row_h;
            if height <= 0.0 || top < offset {
                target = Some(top);
            } else if bottom > offset + height {
                target = Some(bottom - height);
            }
        }
        if !self.ctrl.state.is_loading
            && let Some(offset) = self.restore_offset.take()
        {
            target = Some(offset);
        }
        if let Some(y) = target {
            tx.scroll_to_instant("list-scroll", 0.0, y);
        }
        changed
    }

    /// Guarda a rolagem da pasta atual, para quando se voltar a ela.
    fn remember_offset(&mut self) {
        let st = &self.ctrl.state;
        let tab = st.active_tab();
        if st.is_loading || !tab.search_text.is_empty() || tab.active_search_request.is_some() {
            return;
        }
        let path = &tab.current_path;
        if self.offsets.front().is_none_or(|(p, _)| p != path) {
            self.offsets.retain(|(p, _)| p != path);
            self.offsets.push_front((path.clone(), 0.));
            self.offsets.truncate(64);
        }
        self.offsets.front_mut().unwrap().1 = self.list.offset;
    }

    /// Uma prévia ainda não vale: seleção e ações esperam a pasta terminar de carregar.
    pub(super) fn list_blocked(&self) -> bool {
        self.ctrl.state.is_loading
    }
}

/// O Rune pede todas as chaves ao mudar a lista, inclusive as de fora da tela.
/// Nas listas longas ele indexa blocos. Só os blocos montados constroem as linhas
/// e cada opção mantém a chave do arquivo e a posição para o leitor de tela.
pub(super) fn fixed_rows(
    rows: El,
    count: usize,
    height: f32,
    version: u64,
    key: fn(&GtApp, usize) -> String,
    build: impl Fn(&GtApp, usize) -> El + 'static,
) -> El {
    let rows = rows.growth(GrowthSpec::default());
    if count < 8192 {
        return rows
            .virtual_rows_key_with(
                count,
                height,
                move |s: &GtApp, row, emit| emit(&key(s, row)),
                build,
            )
            .virtual_rows_version(version);
    }
    // Blocos curtos reduzem o trabalho de rolar uma pasta média. Nas listas
    // maiores compensa manter menos chaves no índice do Rune.
    let block_size = if count < 65_536 { 4 } else { 16 };
    let block_height =
        move |block: usize| (count - block * block_size).min(block_size) as f32 * height;
    rows.virtual_rows_key_with(
        count.div_ceil(block_size),
        height * block_size as f32,
        |_: &GtApp, block, emit| emit(&format!("b{block}")),
        move |s: &GtApp, block| {
            let start = block * block_size;
            col().w_full().h(block_height(block)).children(
                (start..(start + block_size).min(count)).map(|row| build(s, row).key(key(s, row))),
            )
        },
    )
    // Uma nova ordem troca os filhos, mas as chaves dos blocos continuam b0, b1, ...
    .virtual_rows_version(("blocks", count))
    // A altura exata do último bloco evita espaço vazio ao saltar para o fim.
    .virtual_row_heights(move |_: &GtApp, block| block_height(block))
    .virtual_row_heights_version((count, height.to_bits()))
    .virtual_overscan(0.1, 0.0)
}

/// Chave da linha do item `item` (índice em `all_items`).
pub(super) fn row_key(item: usize) -> String {
    #[cfg(test)]
    KEY_COUNT.with(|n| n.set(n.get() + 1));
    format!("i{item}")
}

#[cfg(test)]
thread_local! {
    pub(super) static KEY_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
