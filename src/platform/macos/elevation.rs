//! As operações no Mac usam exclusivamente as permissões do usuário atual.
use std::path::{Path, PathBuf};

use crate::core::file_snapshot::CopyConflictMode;

pub fn run_elevated_job_if_asked() -> Option<i32> {
    None
}

pub fn elevation_label() -> &'static str {
    t!("administrador", "administrator")
}

fn unsupported() -> String {
    t!(
        "Operações como administrador não estão disponíveis no macOS.",
        "Administrator operations are not available on macOS."
    )
    .into()
}

pub fn run_root_copy(_: &[PathBuf], _: &Path, _: CopyConflictMode) -> Result<(), String> {
    Err(unsupported())
}

pub use run_root_copy as run_root_move;

pub fn run_root_delete(_: &[PathBuf]) -> Result<(), String> {
    Err(unsupported())
}
