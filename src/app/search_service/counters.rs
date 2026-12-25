//! Contadores comuns aos leitores e os limites de memória da pesquisa.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use super::{FileSearchProgress, MAX_SEARCH_RESULTS};
use crate::core::models::{ContentMatchLine, ContentSearchSummary};
use crate::core::operation_progress::CancelToken;
use crate::core::parallel::ScanErrors;

/// As prévias aceitas contam pelo que ocupam de fato, incluindo os intervalos de destaque,
/// à parte do limite de linhas.
const PREVIEW_BUDGET: u64 = 384 << 20;

fn reserve_preview(summary: &ContentSearchSummary, used: &AtomicU64) -> bool {
    let bytes = summary.lines.capacity() * size_of::<ContentMatchLine>()
        + summary
            .lines
            .iter()
            .map(|l| l.text.capacity() + l.matches.capacity() * size_of::<(usize, usize)>())
            .sum::<usize>();
    used.fetch_add(bytes as u64, Ordering::Relaxed)
        .saturating_add(bytes as u64)
        <= PREVIEW_BUDGET
}

#[derive(Default)]
pub(super) struct SearchCounters {
    pub(super) examined: AtomicU64,
    pub(super) found: AtomicU64,
    pub(super) matching_lines: AtomicU64,
    pub(super) skipped_binary: AtomicU64,
    preview_bytes: AtomicU64,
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

    /// Reserva o lugar de um resultado. O progresso conta apenas os aceitos dentro dos dois
    /// limites de memória; ao atingir um deles a pesquisa para.
    pub(super) fn claim(
        &self,
        preview: Option<&ContentSearchSummary>,
        cancel: &CancelToken,
    ) -> bool {
        if preview.is_none_or(|p| reserve_preview(p, &self.preview_bytes))
            && self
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
