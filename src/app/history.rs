//! Histórico local das operações que terminaram. Só as raízes selecionadas, seus
//! destinos e as ocorrências entram no registro. A pilha de desfazer é independente.
mod store;
#[cfg(test)]
mod tests;
mod worker;

use jiff::Timestamp;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use self::worker::{History, Location, Reply};
use crate::core::operation_progress::{OperationPhase, OperationResult};
use crate::core::search_query::DateRange;

pub const PAGE_SIZE: usize = 25;
pub const MAX_ISSUES: usize = 200;

// Os códigos persistidos não dependem da ordem dos menus nem do idioma da janela.
macro_rules! codes {
    ($name:ident { $($item:ident = $n:literal),+ $(,)? }) => {
        #[repr(i64)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($item = $n),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
        }
        impl rusqlite::types::FromSql for $name {
            fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                match value.as_i64()? {
                    $($n => Ok(Self::$item),)+
                    n => Err(rusqlite::types::FromSqlError::OutOfRange(n)),
                }
            }
        }
    };
}

codes!(Kind {
    Copy = 1, Move = 2, Delete = 3, Duplicate = 4, Rename = 5, Folder = 6,
    File = 7, Permissions = 8, Compress = 9, Extract = 10,
});
codes!(Outcome { Completed = 1, Issues = 2, Canceled = 3 });
codes!(Context { Regular = 1, Admin = 2, Undo = 3 });
codes!(Part { Origin = 1, Target = 2, Issue = 3, Output = 4 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Recent,
    Oldest,
    Largest,
    Longest,
    Fastest,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub scope: Option<Part>,
    pub kind: Option<Kind>,
    pub outcome: Option<Outcome>,
    pub context: Option<Context>,
    pub dates: DateRange,
    pub min_bytes: Option<u64>,
    pub order: Order,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erase {
    One(i64),
    /// Até o último registro conhecido ao abrir a confirmação. IDs não são reutilizados.
    Through(i64),
}

#[derive(Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub number: usize,
    pub high_id: i64,
}

#[derive(Debug, Clone)]
pub struct Summary {
    pub id: i64,
    pub kind: Kind,
    pub context: Context,
    pub outcome: Outcome,
    pub started: Timestamp,
    pub finished: Timestamp,
    pub elapsed: Duration,
    pub first: Option<String>,
    pub target: Option<String>,
    pub origins: usize,
    pub files: Option<u64>,
    pub folders: Option<u64>,
    pub bytes: Option<u64>,
    pub error_count: u64,
}

impl Summary {
    pub fn rate(&self) -> Option<f64> {
        let bytes = self.bytes?;
        if bytes == 0 || self.elapsed.is_zero() || !self.kind.transfers_bytes() {
            return None;
        }
        Some(bytes as f64 / self.elapsed.as_secs_f64())
    }
}

impl Kind {
    fn transfers_bytes(self) -> bool {
        matches!(self, Self::Copy | Self::Move | Self::Duplicate)
    }
}

#[derive(Debug)]
pub struct Line {
    pub part: Part,
    pub value: String,
}

#[derive(Debug)]
struct Record {
    kind: Kind,
    context: Context,
    started: Timestamp,
    finished: Timestamp,
    elapsed: Duration,
    origins: Vec<PathBuf>,
    target: Option<PathBuf>,
    outputs: Vec<PathBuf>,
    bytes: Option<u64>,
    files: Option<u64>,
    folders: Option<u64>,
    cancelled: bool,
    error_count: u64,
    issues: Vec<String>,
}

impl Record {
    fn new(kind: Kind) -> Self {
        let now = Timestamp::now();
        Self {
            kind,
            context: Context::Regular,
            started: now,
            finished: now,
            elapsed: Duration::ZERO,
            origins: Vec::new(),
            target: None,
            outputs: Vec::new(),
            bytes: None,
            files: None,
            folders: None,
            cancelled: false,
            error_count: 0,
            issues: Vec::new(),
        }
    }

    fn outcome(&self) -> Outcome {
        if self.cancelled {
            Outcome::Canceled
        } else if self.error_count > 0 {
            Outcome::Issues
        } else {
            Outcome::Completed
        }
    }
}

/// Captura o início na submissão. A operação manda um único evento ao terminar,
/// antes de a interface receber a confirmação (inclusive ao fechar a janela).
pub struct Ticket {
    send: std::sync::mpsc::Sender<worker::Write>,
    start: Instant,
    record: Record,
}

impl Ticket {
    pub fn context(mut self, context: Context) -> Self {
        self.record.context = context;
        self
    }

    pub fn finish(
        mut self,
        origins: Vec<PathBuf>,
        target: Option<PathBuf>,
        result: &OperationResult,
    ) {
        let p = &result.final_progress;
        // A taxa deve corresponder à duração do motor, antes de preparar o registro.
        self.stop(p.elapsed);
        self.record.cancelled = result.cancelled || p.phase == OperationPhase::Cancelled;
        self.record.error_count = p.errors.max(result.errors.len() as u64);
        self.record.issues = result.errors.iter().take(MAX_ISSUES).cloned().collect();
        self.record.bytes = Some(p.completed_bytes);
        self.record.files = Some(p.completed_files);
        self.record.folders = Some(p.completed_directories);
        self.record.outputs = result
            .created
            .iter()
            .map(|(_, path)| path.clone())
            .collect();
        self.commit(origins, target);
    }

    /// O 7-Zip, as tarefas elevadas e as edições simples não fornecem métricas de bytes.
    pub fn finish_simple(
        mut self,
        origins: Vec<PathBuf>,
        target: Option<PathBuf>,
        error: Option<&str>,
        canceled: bool,
    ) {
        self.stop(Duration::ZERO);
        self.record.cancelled = canceled;
        if let Some(error) = error {
            self.record.error_count = 1;
            self.record.issues.push(error.to_owned());
        }
        self.commit(origins, target);
    }

    fn stop(&mut self, elapsed: Duration) {
        self.record.finished = Timestamp::now();
        self.record.elapsed = if elapsed.is_zero() {
            self.start.elapsed()
        } else {
            elapsed
        };
    }

    fn commit(mut self, origins: Vec<PathBuf>, target: Option<PathBuf>) {
        self.record.origins = origins;
        self.record.target = target;
        let _ = self.send.send(worker::Write::Insert(Box::new(self.record)));
    }
}

/// Nenhum nome de arquivo da configuração fica visível no nome do banco.
pub fn history_path(profile: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let path = std::path::absolute(profile).unwrap_or_else(|_| profile.to_owned());
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let prefix = u128::from_be_bytes(hash[..16].try_into().unwrap());
    crate::platform::paths::state_dir()
        .join("history")
        .join(format!("{prefix:032x}.sqlite3"))
}
