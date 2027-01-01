//! Validação de caminhos e conferência do inventário antes de publicar ou excluir.
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{CopyConflictMode, FileSnapshot, PlannedFile};
use crate::core::operation_progress::CancelToken;
use crate::core::paths::{is_filesystem_root, is_same_or_child, normalize_lexical};
use crate::platform::copier::{cancelled_error, open_source_at, open_source_guarded, snapshot_at};
use crate::platform::fs_ops::{
    check_exact_path, file_snapshot_from_metadata, file_snapshot_with_id, is_link_or_reparse,
    same_path,
};

/// Uma renomeação pode mover o próprio link. A varredura recusa links logo após esta consulta.
pub(super) fn source_metadata(source: &Path) -> io::Result<fs::Metadata> {
    if is_filesystem_root(source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Selecione uma pasta dentro da unidade, não a raiz do sistema de arquivos.",
                "Select a folder inside the drive, not the root of the file system."
            ),
        ));
    }
    check_exact_path(source)?;
    fs::symlink_metadata(source)
}

pub(super) fn source_name(source: &Path) -> io::Result<&OsStr> {
    source.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Nome de origem inválido.", "Invalid source name."),
        )
    })
}

pub(super) fn target_path(source: &Path, is_dir: bool, dest: &Path) -> io::Result<PathBuf> {
    if is_dir && is_same_or_child(dest, source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "O destino não pode ser a própria origem nem uma subpasta dela.",
                "The destination cannot be the source itself or one of its subfolders."
            ),
        ));
    }
    Ok(dest.join(source_name(source)?))
}

pub(super) fn special_file_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!(
            "Arquivo especial (FIFO/socket/dispositivo) ignorado.",
            "Special file (FIFO/socket/device) skipped."
        ),
    )
}

pub(super) fn same_path_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!(
            "A origem e o destino do arquivo são o mesmo caminho.",
            "The source and the destination of the file are the same path."
        ),
    )
}

fn changed_error() -> io::Error {
    io::Error::other(t!(
        "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
        "File changed after the scan. Refresh the list and try again."
    ))
}

fn check_source(file: &PlannedFile, meta: &fs::Metadata) -> io::Result<FileSnapshot> {
    let current = file_snapshot_from_metadata(&file.source, meta);
    if meta.is_dir() || current.is_link() != file.snapshot.is_link() {
        return Err(changed_error());
    }
    if !meta.is_file() && !current.is_link() {
        return Err(special_file_error());
    }
    if let Some(old) = file.existing_target
        && (old.dev, old.ino) != (0, 0)
        && (old.dev, old.ino) == (current.dev, current.ino)
    {
        return Err(same_path_error());
    }
    let expected = (file.snapshot.dev, file.snapshot.ino);
    if !current.matches_content(&file.snapshot)
        || (expected != (0, 0)
            && (current.dev, current.ino) != expected
            // Pela pasta: a consulta seguiria um link.
            && crate::platform::fs_ops::stable_file_ids(
                file.source.parent().unwrap_or(&file.source),
            ))
    {
        return Err(changed_error());
    }
    Ok(current)
}

impl PlannedFile {
    pub(super) fn validate_source(&self) -> io::Result<FileSnapshot> {
        let meta = fs::symlink_metadata(&self.source)?;
        if !self.snapshot.is_link() {
            reject_symlink(&meta)?;
        }
        check_source(self, &meta)
    }

    pub(super) fn open_source(&self) -> io::Result<fs::File> {
        self.open_checked().map(|(src, _, _)| src)
    }

    pub(super) fn open_source_with_blocks(&self) -> io::Result<(fs::File, u64)> {
        self.open_checked().map(|(src, _, blocks)| (src, blocks))
    }

    /// Abre a origem via `openat` na pasta já aberta (`O_PATH`), evitando re-caminhar o prefixo
    /// completo no VFS em lotes de arquivos pequenos da mesma pasta.
    pub(super) fn open_source_at_with_blocks(
        &self,
        src_dir: Option<&fs::File>,
    ) -> io::Result<(fs::File, u64)> {
        use std::os::unix::fs::MetadataExt;
        let src = match (src_dir, self.source.file_name()) {
            (Some(dir), Some(name)) => open_source_at(dir, name)?,
            _ => open_source_guarded(&self.source, &self.snapshot)?,
        };
        let meta = src.metadata()?;
        check_source(self, &meta)?;
        Ok((src, meta.blocks()))
    }

    fn open_checked(&self) -> io::Result<(fs::File, FileSnapshot, u64)> {
        use std::os::unix::fs::MetadataExt;
        let src = open_source_guarded(&self.source, &self.snapshot)?;
        let meta = src.metadata()?;
        let current = check_source(self, &meta)?;
        Ok((src, current, meta.blocks()))
    }

    /// Mantém o descritor aberto até a segunda conferência, imediatamente antes da publicação.
    pub(super) fn finish_read(&self, src: fs::File, cancel: &CancelToken) -> io::Result<()> {
        use std::os::unix::fs::FileExt;
        check_source(self, &src.metadata()?)?;
        // O `/proc` e alguns servidores montados informam um tamanho menor que o conteúdo.
        if src.read_exact_at(&mut [0], self.snapshot.len).is_ok() {
            return Err(io::Error::other(t!(
                "O arquivo tem mais dados do que o tamanho informado. A cópia ficaria incompleta.",
                "The file has more data than its reported size. The copy would be incomplete."
            )));
        }
        drop(src);
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        Ok(())
    }

    pub(super) fn check_copy_paths(&self, target: &Path) -> io::Result<()> {
        if same_path(&self.source, target) {
            return Err(same_path_error());
        }
        self.validate_target(target)
    }

    pub(super) fn validate_target(&self, target: &Path) -> io::Result<()> {
        let meta = probe_destination_path(target, false)?;
        if self.conflict_mode != CopyConflictMode::Replace {
            return Ok(());
        }
        self.check_destination_snapshot(meta.map(|m| destination_snapshot(target, &m)))
    }

    pub(super) fn validate_replacement_at(&self, dir: &fs::File, name: &OsStr) -> io::Result<()> {
        let current = match snapshot_at(dir, name) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        self.check_destination_snapshot(current)
    }

    fn check_destination_snapshot(&self, current: Option<FileSnapshot>) -> io::Result<()> {
        // O mesmo arquivo do inventário: identidade, conteúdo e permissão. A data de acesso fica de
        // fora, porque uma simples leitura por outro programa a muda.
        let unchanged = match (&self.existing_target, &current) {
            (None, None) => true,
            (Some(old), Some(new)) => {
                (old.dev, old.ino, old.mode) == (new.dev, new.ino, new.mode)
                    && old.matches_content(new)
            }
            _ => false,
        };
        if !unchanged {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                if self.existing_target.is_none() {
                    t!(
                        "Um arquivo apareceu no destino após o inventário e foi preservado. Atualize a lista e tente novamente.",
                        "A file appeared at the destination after the inventory and was preserved. Refresh the list and try again."
                    )
                } else {
                    t!(
                        "O arquivo de destino foi alterado ou removido após o inventário e foi preservado. Atualize a lista e tente novamente.",
                        "The destination file was changed or removed after the inventory and was preserved. Refresh the list and try again."
                    )
                },
            ));
        }
        Ok(())
    }
}

pub fn capture_destination_file(path: &Path) -> io::Result<Option<FileSnapshot>> {
    Ok(probe_destination_leaf(path, false)?.map(|m| destination_snapshot(path, &m)))
}

pub(super) fn destination_snapshot(path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    file_snapshot_with_id(path, meta)
}

/// Validates every existing path component from `/` down to `path` to block symlink traversal
/// and file-vs-directory type collisions.
pub fn validate_destination_path(path: &Path, expect_directory: bool) -> io::Result<()> {
    probe_destination_path(path, expect_directory).map(|_| ())
}

/// Confere cada componente e devolve os metadados do último sem outro acesso ao disco.
pub(super) fn probe_destination_path(
    path: &Path,
    expect_directory: bool,
) -> io::Result<Option<fs::Metadata>> {
    let full = normalize_lexical(path);
    let chain: Vec<&Path> = full.ancestors().collect();
    for (index, component) in chain.iter().enumerate().rev() {
        let meta = probe_destination_leaf(component, index != 0 || expect_directory)?;
        if index == 0 || meta.is_none() {
            return Ok(meta);
        }
    }
    Ok(None)
}

/// Só o último componente, para um item cuja pasta-mãe já passou por `validate_destination_path`:
/// na varredura isso troca um `lstat` por componente do caminho por um único. `None`: não existe.
pub(super) fn probe_destination_leaf(
    path: &Path,
    expect_directory: bool,
) -> io::Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    reject_symlink(&meta)?;
    if meta.is_dir() != expect_directory {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            if expect_directory {
                t!(
                    "Uma pasta de destino coincide com um arquivo existente; o item foi preservado.",
                    "A destination folder matches an existing file; the item was preserved."
                )
            } else {
                t!(
                    "Um arquivo de destino coincide com uma pasta existente; a pasta foi preservada.",
                    "A destination file matches an existing folder; the folder was preserved."
                )
            },
        ));
    }
    Ok(Some(meta))
}

pub(super) fn link_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!(
            "Link ou junção ignorado; não é percorrido.",
            "Link or junction skipped; it is not traversed."
        ),
    )
}

pub(super) fn reject_symlink(meta: &fs::Metadata) -> io::Result<()> {
    if is_link_or_reparse(meta) {
        return Err(link_error());
    }
    Ok(())
}
