//! Operações em segundo plano: cópia, movimentação, exclusão, permissões e 7-Zip.
use jiff::Timestamp;
use std::path::PathBuf;

use crate::core::operation_progress::{CancelToken, OperationProgress};
use crate::core::settings::OperationProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Copy,
    Move,
    Delete,
    Permissions,
    RootCopy,
    RootMove,
    RootDelete,
    ArchiveCompress,
    ArchiveExtract,
}

/// Uma operação em segundo plano, com progresso e resultado próprios.
#[derive(Debug, Clone)]
pub struct OperationTask {
    pub id: u64,
    pub kind: OperationKind,
    pub summary: String,
    pub profile: OperationProfile,
    pub cancel: Option<CancelToken>,
    pub finished_at: Option<Timestamp>,
    pub progress: Option<OperationProgress>,
    pub simple_percent: Option<u8>,
    pub status_text: String,
    pub is_running: bool,
    pub cancelled: bool,
    pub error_count: usize,
    /// Primeiras mensagens de erro (limitadas) para exibição no painel de operações.
    pub error_samples: Vec<String>,
}

impl OperationTask {
    pub fn is_cancelling(&self) -> bool {
        self.is_running
            && self
                .cancel
                .as_ref()
                .map(|c| c.is_cancelled())
                .unwrap_or(false)
    }

    pub fn is_indeterminate(&self) -> bool {
        if !self.is_running {
            return false;
        }
        if let Some(ref p) = self.progress {
            return p.is_indeterminate();
        }
        match self.kind {
            OperationKind::RootCopy | OperationKind::RootMove | OperationKind::RootDelete => true,
            OperationKind::ArchiveCompress | OperationKind::ArchiveExtract => {
                self.simple_percent.is_none_or(|pct| pct == 0)
            }
            OperationKind::Copy
            | OperationKind::Move
            | OperationKind::Delete
            | OperationKind::Permissions => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

/// A operação ainda não escreveu nada. A escolha do usuário decidirá como prosseguir.
#[derive(Debug)]
pub struct TransferConflict {
    pub paths: Vec<PathBuf>,
    pub target: PathBuf,
    pub kind: Transfer,
    pub as_root: bool,
    pub conflicts: Vec<String>,
}

/// Raízes publicadas pelo motor, prontas para uma única ação de desfazer.
#[derive(Debug)]
pub enum TransferChange {
    /// A conclusão é a do executor, mesmo quando a janela demora a ler o evento.
    Copied {
        paths: Vec<PathBuf>,
        completed: Timestamp,
    },
    /// Pasta de origem → pares (caminho original, destino efetivo).
    Moved(std::collections::BTreeMap<PathBuf, Vec<(PathBuf, PathBuf)>>),
}
