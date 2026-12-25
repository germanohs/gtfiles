//! Itens a compactar: pasta comum, nome sugerido e a lista entregue ao 7-Zip.
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::PathBuf;

use super::{CompressionFormat, CompressionOptions, safe_name};
use crate::core::paths::{RootSet, sorted_selection, validate_operation_paths};

pub(super) struct CompressionSelection {
    pub(super) common: PathBuf,
    paths: Vec<PathBuf>,
    single_dir: bool,
}

impl CompressionSelection {
    /// Sem repetições nem itens que já estão dentro de uma pasta selecionada.
    pub(super) fn normalize(selection: &[PathBuf]) -> io::Result<Self> {
        validate_operation_paths(selection, None)
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let mut paths = Vec::new();
        let mut dirs = RootSet::default();
        let mut seen = HashSet::new();
        let mut single_dir = false;
        for path in sorted_selection(selection) {
            if dirs.covers(&path) || !seen.insert(path.clone()) {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                dirs.insert(&path);
                single_dir = true;
            }
            paths.push(path);
        }

        if paths.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Selecione os arquivos ou pastas que deseja compactar.",
                    "Select the files or folders you want to compress."
                ),
            ));
        }

        Ok(Self {
            common: common_parent(&paths)?,
            single_dir: paths.len() == 1 && single_dir,
            paths,
        })
    }

    /// O nome escolhido pelo usuário ou, sem ele, um nome livre.
    pub(super) fn destination(&self, options: &CompressionOptions) -> io::Result<PathBuf> {
        let Some(custom) = &options.archive_name else {
            return Ok(self.suggest_path(options.format));
        };
        let trimmed = custom.trim();
        if !crate::core::paths::is_valid_entry_name(trimmed) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Nome de arquivo compactado inválido.",
                    "Invalid archive file name."
                ),
            ));
        }
        let ext = options.format.extension();
        let file_name = if trimmed.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
            trimmed.to_string()
        } else {
            format!("{trimmed}.{ext}")
        };
        let path = self.common.join(file_name);
        // O 7-Zip acrescentaria a seleção dentro do arquivo que já existe.
        if fs::symlink_metadata(&path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                tf!(
                    "Já existe um item chamado {}.",
                    "An item named {} already exists.",
                    path.display()
                ),
            ));
        }
        Ok(path)
    }

    pub(super) fn suggest_path(&self, format: CompressionFormat) -> PathBuf {
        let base = match self.paths.as_slice() {
            [path] if self.single_dir => path.file_name(),
            [path] => path.file_stem(),
            _ => self.common.file_name(),
        };
        let clean = safe_name(&base.unwrap_or_default().to_string_lossy());
        let ext = format.extension();
        let mut destination = self.common.join(format!("{clean}.{ext}"));
        let mut index = 2u32;
        while fs::symlink_metadata(&destination).is_ok() {
            destination = self.common.join(format!("{clean} ({index}).{ext}"));
            index += 1;
        }
        destination
    }

    /// Um caminho relativo por linha, no formato do `-i@`.
    pub(super) fn list(&self) -> String {
        let mut list_content = String::new();
        for p in &self.paths {
            let rel = p.strip_prefix(&self.common).unwrap_or(p);
            list_content.push_str("./");
            list_content.push_str(&rel.to_string_lossy());
            list_content.push('\n');
        }
        list_content
    }
}

/// A pasta mais funda que contém todos os itens.
fn common_parent(paths: &[PathBuf]) -> io::Result<PathBuf> {
    let mut common = paths[0]
        .parent()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Selecione uma pasta dentro do sistema de arquivos para compactar.",
                    "Select a folder inside the file system to compress."
                ),
            )
        })?
        .to_path_buf();

    for path in paths {
        while !path.starts_with(&common) {
            common = common
                .parent()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        t!(
                            "Não foi possível determinar uma pasta comum para compactar a seleção.",
                            "Could not determine a common folder to compress the selection."
                        ),
                    )
                })?
                .to_path_buf();
        }
    }
    Ok(common)
}
