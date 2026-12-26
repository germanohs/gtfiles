//! A seleção segue o arquivo marcado, mesmo se mudou durante a ordenação.
use crate::core::models::{PARALLEL_SORT_THRESHOLD, SortColumn};
use crate::core::search_results::ResultRows;
use crate::gui::app::{GtApp, ToastKind};
use crate::gui::sorting::Sorting;
use kit_rune::prelude::Tx;

impl GtApp {
    pub(super) fn sort_results(&mut self, column: SortColumn) {
        let st = &self.ctrl.state;
        if st.visible.len() > PARALLEL_SORT_THRESHOLD {
            Sorting::click(
                &mut self.adv_search.sorting,
                &self.ctrl,
                &self.waker,
                st.result_order,
                column,
                ResultRows::for_list,
            );
        } else {
            self.adv_search.sorting = None;
            let marked = self
                .current_result()
                .and_then(|row| st.result_rows.file_at(row));
            self.ctrl.sort_results(column);
            self.restore_mark(marked);
        }
    }

    pub(in crate::gui) fn poll_result_sort(&mut self, tx: &mut Tx) -> bool {
        if self.adv_search.sorting.is_none() {
            return false;
        }
        match Sorting::poll(
            &mut self.adv_search.sorting,
            &self.ctrl,
            &self.waker,
            self.ctrl.state.result_order,
        ) {
            Some(Ok((order, rows))) => {
                let marked = self
                    .current_result()
                    .and_then(|row| self.ctrl.state.result_rows.file_at(row));
                self.ctrl.state.result_order = order;
                self.ctrl.state.result_rows = rows;
                self.restore_mark(marked);
                tx.scroll_to_instant(self.results_scroll_key(), 0.0, 0.0);
            }
            Some(Err(message)) => self.toast(message, ToastKind::Error),
            None => {}
        }
        self.adv_search.sorting.is_none()
    }

    fn restore_mark(&mut self, marked: Option<usize>) {
        if let Some(row) = marked.and_then(|file| self.ctrl.state.result_rows.row_of(file)) {
            self.mark_result(row);
        }
    }
}
