//! Contadores compartilhados pelos leitores de uma pesquisa.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use super::{FileSearchProgress, MAX_SEARCH_RESULTS};
use crate::core::operation_progress::CancelToken;
use crate::core::parallel::ScanErrors;

#[derive(Default)]
pub(super) struct SearchCounters {
    pub(super) examined: AtomicU64,
    pub(super) found: AtomicU64,
    pub(super) matching_lines: AtomicU64,
    pub(super) skipped_binary: AtomicU64,
    pub(super) truncated: AtomicBool,
    pub(super) errors: ScanErrors,
}

impl SearchCounters {
    pub(super) fn snapshot(&self, started: Instant) -> FileSearchProgress {
        FileSearchProgress {
            examined_files: self.examined.load(Ordering::Relaxed),
            found_files: self.found.load(Ordering::Relaxed) as usize,
            skipped_binary: self.skipped_binary.load(Ordering::Relaxed),
            matching_lines: self.matching_lines.load(Ordering::Relaxed),
            elapsed: started.elapsed(),
        }
    }

    /// Em buscas por conteúdo, toda correspondência entra na lista e nos totais.
    pub(super) fn record_content_hit(&self, matching_lines: u64) {
        self.matching_lines
            .fetch_add(matching_lines, Ordering::Relaxed);
        self.found.fetch_add(1, Ordering::Relaxed);
    }

    /// Só as buscas sem conteúdo (nome ou datas) podem parar no limite de itens.
    pub(super) fn claim_without_content(&self, cancel: &CancelToken) -> bool {
        if self
            .found
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < MAX_SEARCH_RESULTS as u64).then_some(n + 1)
            })
            .is_ok()
        {
            return true;
        }
        self.truncated.store(true, Ordering::Relaxed);
        cancel.cancel();
        false
    }
}
