//! Conexões independentes em WAL. Cada resultado e todos os seus itens são
//! publicados na mesma transação. A consulta vê uma página de um único instante.
mod query;

use super::*;
use crate::core::{fold::fold_char, parallel::available_threads};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::fs::{DirBuilder, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::sync::LazyLock;

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(super) struct Store(Connection);

const APPLICATION_ID: i64 = 0x47544648; // GTFH

const SCHEMA: &str = "
CREATE TABLE operation (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind INTEGER NOT NULL, context INTEGER NOT NULL, outcome INTEGER NOT NULL,
    started INTEGER NOT NULL, finished INTEGER NOT NULL, elapsed_us INTEGER NOT NULL,
    first TEXT, target TEXT, origins INTEGER NOT NULL,
    files INTEGER, folders INTEGER, bytes INTEGER, errors INTEGER NOT NULL
) STRICT;
CREATE INDEX by_time ON operation(finished, id);
CREATE INDEX by_kind ON operation(kind, finished, id);
CREATE INDEX by_result ON operation(outcome, finished, id);
CREATE TABLE line (
    operation_id INTEGER NOT NULL REFERENCES operation(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL, part INTEGER NOT NULL, value TEXT NOT NULL, folded TEXT NOT NULL,
    PRIMARY KEY (operation_id, seq)
) STRICT, WITHOUT ROWID;
PRAGMA user_version=1;";

fn private_dir(path: &Path) -> Result<&Path> {
    let dir = path.parent().ok_or("missing parent")?;
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let d = dir.symlink_metadata()?;
    if !d.is_dir() || d.mode() & 0o077 != 0 || d.uid() != crate::platform::fs_ops::effective_uid() {
        return Err(t!(
            "A pasta do histórico precisa ser privada (0700).",
            "The history directory must be private (0700)."
        )
        .into());
    }
    Ok(dir)
}

fn prepare_file(path: &Path) -> Result<()> {
    private_dir(path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o077 != 0
        || meta.uid() != crate::platform::fs_ops::effective_uid()
    {
        return Err(t!(
            "O histórico requer um arquivo privado (0600).",
            "History requires a private file (0600)."
        )
        .into());
    }
    Ok(())
}

impl Store {
    /// VACUUM INTO captura uma visão consistente, inclusive alterações no WAL.
    /// Só publica o arquivo completo e nunca substitui um banco já existente.
    pub(super) fn open_from(path: &Path, source: Option<&Path>) -> Result<Self> {
        if !path.try_exists()?
            && let Some(old) = source
            && old != path
            && old.try_exists()?
        {
            let previous = Self::open(old)?;
            let tmp = tempfile::NamedTempFile::new_in(private_dir(path)?)?;
            previous
                .0
                .execute("VACUUM INTO ?1", [tmp.path().to_str().ok_or("UTF-8")?])?;
            tmp.as_file().sync_all()?;
            if let Err(e) = tmp.persist_noclobber(path)
                && e.error.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(e.error.into());
            }
        }
        Self::open(path)
    }

    pub(super) fn expire(&self, days: u32, now: Timestamp) -> Result<usize> {
        if days == 0 {
            return Ok(0);
        }
        let cutoff = now.as_millisecond() - i64::from(days) * 86_400_000;
        Ok(self
            .0
            .execute("DELETE FROM operation WHERE finished < ?1", [cutoff])?)
    }

    pub(super) fn open(path: &Path) -> Result<Self> {
        prepare_file(path)?;
        let mut db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(Duration::from_secs(4))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;
            PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY; PRAGMA threads=4;",
        )?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version == 0 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Duas janelas podem criar o mesmo banco ao mesmo tempo.
            let empty: bool =
                tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                    r.get(0)
                })?;
            if empty {
                tx.execute_batch(SCHEMA)?;
                tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            }
            tx.commit()?;
        }
        let id: i64 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if id != APPLICATION_ID || version != 1 {
            return Err(t!(
                "Formato de histórico incompatível.",
                "Incompatible history format."
            )
            .into());
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        Ok(Self(db))
    }

    pub(super) fn insert(&mut self, op: &Record) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("INSERT INTO operation
            (kind,context,outcome,started,finished,elapsed_us,first,target,origins,files,folders,bytes,errors)
            VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)", params![
                op.kind as i64, op.context as i64, op.outcome() as i64,
                op.started.as_millisecond(), op.finished.as_millisecond(), op.elapsed.as_micros() as i64,
                op.origins.first().map(|p| clean(&p.to_string_lossy())),
                op.target.as_ref().or(op.outputs.first()).map(|p| clean(&p.to_string_lossy())),
                op.origins.len(), op.files, op.folders, op.bytes, op.error_count,
            ])?;
        let id = tx.last_insert_rowid();
        let mut put =
            tx.prepare("INSERT INTO line(operation_id,seq,part,value,folded) VALUES(?,?,?,?,?)")?;
        let mut seq = 0;
        let mut line = |role: Part, (value, folded): (String, String)| -> Result<()> {
            put.execute(params![id, seq, role as i64, value, folded])?;
            seq += 1;
            Ok(())
        };
        // Mostra os erros e o destino solicitado já na primeira página.
        for error in &op.issues {
            line(Part::Issue, prepare(error))?;
        }
        if let Some(path) = &op.target {
            line(Part::Target, prepare(&path.to_string_lossy()))?;
        }
        for (part, paths) in [(Part::Origin, &op.origins), (Part::Output, &op.outputs)] {
            // Lotes limitam o pico de memória mesmo ao selecionar centenas de milhares
            // de itens. O pool preserva a ordem, sem reservar os núcleos da cópia.
            for chunk in paths.chunks(2048) {
                let prepare_path = |p: &PathBuf| prepare(&p.to_string_lossy());
                if chunk.len() >= 128
                    && let Some(pool) = &*POOL
                {
                    let batch: Vec<_> =
                        pool.install(|| chunk.par_iter().map(prepare_path).collect());
                    for item in batch {
                        line(part, item)?;
                    }
                } else {
                    for path in chunk {
                        line(part, prepare_path(path))?;
                    }
                }
            }
        }
        drop(put);
        tx.commit()?;
        Ok(())
    }

    pub(super) fn erase(&mut self, what: Erase) -> Result<()> {
        let (sql, id) = match what {
            Erase::One(id) => ("DELETE FROM operation WHERE id=?", id),
            Erase::Through(id) => ("DELETE FROM operation WHERE id<=?", id),
        };
        self.0.execute(sql, [id])?;
        // O registro já foi apagado. Leitores de outra janela podem adiar o checkpoint.
        let _ = self.0.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    }
}

static POOL: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    rayon::ThreadPoolBuilder::new()
        .num_threads(available_threads().clamp(1, 4))
        .thread_name(|i| format!("gt-history-{i}"))
        .build()
        .ok()
});

fn clean(value: &str) -> String {
    static USER_INFO: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"([a-zA-Z][a-zA-Z0-9+.\-]*://)[^/\s]*@").unwrap());
    if value.contains("://") && value.contains('@') {
        return USER_INFO.replace_all(value, "${1}").into_owned();
    }
    value.to_owned()
}

fn fold(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '\u{0300}'..='\u{036f}'))
        .flat_map(fold_char)
        .collect()
}

fn prepare(value: &str) -> (String, String) {
    let value = clean(value);
    let folded = fold(&value);
    (value, folded)
}
