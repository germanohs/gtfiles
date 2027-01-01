//! Regras de cópia e renomeação compartilhadas pelos sistemas de arquivos.
use std::fs::{self, File};
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::copier::{NativeCopier, rename_noreplace};
use super::fs_ops::same_path;
use crate::core::file_snapshot::{EntryKind, ScanEntry};
use crate::core::{
    file_snapshot::FileSnapshot,
    operation_progress::CancelToken,
    paths::{is_filesystem_root, normalize_lexical, validate_operation_paths},
};

/// Cache de 1 entrada por executor para descritores `O_PATH` de pastas de destino abertas sem
/// seguir links. Manter no máximo 1 pasta aberta por thread evita ultrapassar o limite inicial
/// de 64 descritores do kernel Linux (`NR_OPEN_DEFAULT`), cuja expansão (`expand_fdtable`) dispara
/// `synchronize_rcu()` e pausa todas as threads de cópia por ~10–17 ms.
#[derive(Default)]
pub(crate) struct DirCache {
    path: PathBuf,
    file: Option<File>,
}

impl DirCache {
    pub(crate) fn take(&mut self, parent: &Path) -> Option<File> {
        if self.path.as_os_str() == parent.as_os_str() {
            self.file.take()
        } else {
            None
        }
    }

    pub(crate) fn keep(&mut self, parent: &Path, dir: File) {
        if self.path.as_os_str() != parent.as_os_str() {
            parent.clone_into(&mut self.path);
        }
        self.file = Some(dir);
    }

    pub(crate) fn clear(&mut self) {
        self.path.clear();
        self.file = None;
    }

    pub(crate) fn get_or_open<F>(&mut self, parent: &Path, open: F) -> io::Result<Option<&File>>
    where
        F: FnOnce(&Path) -> io::Result<Option<File>>,
    {
        if self.path.as_os_str() == parent.as_os_str() && self.file.is_some() {
            return Ok(self.file.as_ref());
        }
        // Fecha o descritor anterior antes de abrir o novo para manter o processo abaixo de 64 FDs.
        self.file = None;
        let Some(file) = open(parent)? else {
            return Ok(None);
        };
        parent.clone_into(&mut self.path);
        self.file = Some(file);
        Ok(self.file.as_ref())
    }
}

impl NativeCopier {
    pub fn take_dest_dir(&mut self, parent: &Path) -> Option<File> {
        self.dest_dir.take(parent)
    }

    pub fn keep_dest_dir(&mut self, parent: &Path, dir: File) {
        self.dest_dir.keep(parent, dir);
    }

    pub fn clear_dest_dir(&mut self) {
        self.dest_dir.clear();
    }
}

pub fn cancelled_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        t!("Operação cancelada.", "Operation canceled."),
    )
}

impl NativeCopier {
    /// O motor escolhe o nome temporário e publica o arquivo depois da verificação.
    pub fn copy_to_new_file<F>(
        &mut self,
        src: &mut File,
        meta: &FileSnapshot,
        path: &Path,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<bool>
    where
        F: FnMut(u64) -> io::Result<()>,
    {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let mut options = File::options();
        options.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .mode(0o600);
        }
        let mut dst = options.open(path)?;
        self.fill(src, meta, &mut dst, cancel, on_written, Some(path))?;
        Ok(true)
    }
}

pub(super) fn truncated_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        t!(
            "O arquivo foi truncado durante a cópia.",
            "The file was truncated during the copy."
        ),
    )
}

/// Caminho comum de cópia com o buffer reutilizado pelo leitor. O intervalo
/// pode acabar antes do fim do arquivo, por exemplo, numa região esparsa.
/// As posições são explícitas: a busca por buracos move o cursor da origem.
pub(super) fn copy_buffered(
    src: &File,
    dst: &File,
    Range { start, end }: Range<u64>,
    buffer: &mut [u8],
    cancel: &CancelToken,
    on_written: &mut impl FnMut(u64) -> io::Result<()>,
) -> io::Result<()> {
    let mut pos = start;
    while pos < end {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let want = (end - pos).min(buffer.len() as u64) as usize;
        let n = match src.read_at(&mut buffer[..want], pos) {
            Ok(0) => return Err(truncated_error()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        dst.write_all_at(&buffer[..n], pos)?;
        pos += n as u64;
        on_written(n as u64)?;
    }
    Ok(())
}

pub fn atomic_replace(tmp_path: &Path, target_path: &Path) -> io::Result<()> {
    fs::rename(tmp_path, target_path)
}

pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Lista nome, tipo e retrato de cada item, sem seguir links. `each` devolve `false` para parar.
/// Um erro ao ler a própria pasta no meio da listagem chega a `each` como `Err`.
pub fn scan_dir_plain(
    dir: &Path,
    each: &mut dyn FnMut(io::Result<ScanEntry>) -> bool,
) -> io::Result<()> {
    use super::fs_ops::{check_exact_path, file_snapshot_from_metadata};
    for entry in fs::read_dir(dir)? {
        let entry = entry.map(|e| {
            let name = e.file_name();
            let info = check_exact_path(Path::new(&name))
                .and_then(|_| e.metadata())
                .map(|meta| {
                    let kind = if is_link_or_reparse(&meta) {
                        EntryKind::Link
                    } else if meta.is_dir() {
                        EntryKind::Directory
                    } else if meta.is_file() {
                        EntryKind::File
                    } else {
                        EntryKind::Other
                    };
                    (kind, file_snapshot_from_metadata(dir, &meta))
                });
            ScanEntry { name, info }
        });
        if !each(entry) {
            break;
        }
    }
    Ok(())
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    if !same_path(source, target) {
        return rename_noreplace(source, target);
    }

    // Em volumes que ignoram maiúsculas, os dois nomes podem apontar para a mesma entrada.
    // Nem a troca de nome nem a recuperação podem sobrescrever uma entrada criada no meio.
    let tmp = source.with_file_name(format!(".gt-rename-{}", Uuid::new_v4().simple()));
    rename_noreplace(source, &tmp)?;
    // Uma troca de caixa libera o destino. Outro link físico continua ocupando o nome.
    // A publicação continua sem substituição, mesmo se o nome surgir entre as chamadas.
    let publish = match fs::symlink_metadata(target) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("Destino já existe", "Destination already exists"),
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => rename_noreplace(&tmp, target),
        Err(e) => Err(e),
    };
    if let Err(err) = publish {
        if let Err(restore) = rename_noreplace(&tmp, source) {
            return Err(io::Error::other(tf!(
                "{err}. Falha ao restaurar o nome ({restore}). Verifique o arquivo em {}.",
                "{err}. Could not restore the name ({restore}). Check the file at {}.",
                tmp.display()
            )));
        }
        return Err(err);
    }
    Ok(())
}

/// Valida os caminhos antes de executar uma transferência como root.
pub(super) fn transfer_paths(
    sources: &[PathBuf],
    destination: &Path,
    moving: bool,
) -> Result<(Vec<PathBuf>, PathBuf), String> {
    if sources.is_empty() {
        let message = if moving {
            t!(
                "Nenhum arquivo ou pasta selecionado para mover.",
                "No file or folder selected to move."
            )
        } else {
            t!(
                "Nenhum arquivo ou pasta selecionado para copiar.",
                "No file or folder selected to copy."
            )
        };
        return Err(message.to_string());
    }
    validate_operation_paths(sources, Some(destination))?;
    let dest = normalize_lexical(destination);
    if !dest.is_dir() {
        return Err(tf!(
            "Pasta de destino inválida ou inexistente: {}",
            "Invalid or missing destination folder: {}",
            dest.display()
        ));
    }
    let mut paths = Vec::with_capacity(sources.len());
    for source in sources {
        let path = normalize_lexical(source);
        if moving {
            if is_filesystem_root(&path) {
                return Err(t!(
                    "Operação bloqueada: não é permitido mover a raiz do sistema (/).",
                    "Operation blocked: moving the system root (/) is not allowed."
                )
                .to_string());
            }
            if dest.starts_with(&path) {
                return Err(t!(
                    "O destino não pode ser a própria origem nem uma subpasta dela.",
                    "The destination cannot be the source itself or one of its subfolders."
                )
                .to_string());
            }
            if path.parent() == Some(dest.as_path()) {
                return Err(tf!(
                    "{} já está na pasta de destino.",
                    "{} is already in the destination folder.",
                    path.display()
                ));
            }
        } else if path == dest {
            return Err(t!(
                "A origem e o destino são o mesmo diretório.",
                "The source and the destination are the same directory."
            )
            .to_string());
        }
        paths.push(path);
    }
    Ok((paths, dest))
}

pub(super) fn deletion_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err(t!(
            "Nenhum item selecionado para excluir.",
            "No item selected to delete."
        )
        .to_string());
    }
    validate_operation_paths(paths, None)?;
    paths
        .iter()
        .map(|path| {
            let path = normalize_lexical(path);
            if is_filesystem_root(&path) {
                return Err(t!(
                    "Operação bloqueada: não é permitido excluir a raiz da unidade/sistema.",
                    "Operation blocked: deleting the root of the drive/system is not allowed."
                )
                .to_string());
            }
            Ok(path)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn buffered_copy_respects_length_cancellation_and_eof() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("origem");
        let dst = dir.path().join("copia");
        fs::write(&src, b"0123456789").unwrap();
        let token = CancelToken::new();
        let run = |len, cancel| {
            let mut written = 0;
            let res = copy_buffered(
                &File::open(&src).unwrap(),
                &File::create(&dst).unwrap(),
                0..len,
                &mut [0; 4],
                &token,
                &mut |n| {
                    written += n;
                    if cancel {
                        token.cancel();
                    }
                    Ok(())
                },
            );
            assert_eq!(fs::metadata(&dst).unwrap().len(), written);
            res
        };
        run(7, false).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"0123456");
        assert_eq!(
            run(11, false).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            run(10, true).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read(&dst).unwrap(), b"0123");
    }

    #[test]
    fn case_only_rename_keeps_other_entries() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("arquivo");
        let dst = dir.path().join("Arquivo");
        let other = dir.path().join("outro");
        fs::write(&src, "original").unwrap();
        fs::write(&other, "existente").unwrap();
        assert_eq!(
            safe_rename(&src, &other).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        safe_rename(&src, &dst).unwrap();
        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 2);
        assert!(entries.contains(&dst));
        assert_eq!(fs::read_to_string(dst).unwrap(), "original");
        assert_eq!(fs::read_to_string(other).unwrap(), "existente");
    }

    #[test]
    fn case_only_rename_preserves_the_contents_and_requested_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("documento.txt");
        let b = dir.path().join("Documento.txt");
        fs::write(&a, b"data").unwrap();
        safe_rename(&a, &b).unwrap();
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["Documento.txt"]);
        assert_eq!(fs::read(b).unwrap(), b"data");
    }

    #[test]
    fn dir_cache_reuses_same_parent_and_replaces_on_miss() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let mut cache = DirCache::default();
        let mut opens = 0usize;
        let open_dir = |p: &Path, count: &mut usize| -> io::Result<Option<File>> {
            *count += 1;
            Ok(Some(File::open(p)?))
        };
        assert!(
            cache
                .get_or_open(&a, |p| open_dir(p, &mut opens))
                .unwrap()
                .is_some()
        );
        assert!(
            cache
                .get_or_open(&a, |p| open_dir(p, &mut opens))
                .unwrap()
                .is_some()
        );
        assert_eq!(opens, 1);
        assert!(
            cache
                .get_or_open(&b, |p| open_dir(p, &mut opens))
                .unwrap()
                .is_some()
        );
        assert_eq!(opens, 2);
        let taken = cache.take(&b).expect("b cached");
        assert!(cache.take(&b).is_none());
        cache.keep(&b, taken);
        assert!(cache.take(&a).is_none());
        cache.clear();
        assert!(cache.take(&b).is_none());
    }

    #[test]
    fn rename_to_existing_hard_link_restores_the_original_name() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::write(&a, b"data").unwrap();
        fs::hard_link(&a, &b).unwrap();
        assert!(safe_rename(&a, &b).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"data");
        assert_eq!(fs::read(&b).unwrap(), b"data");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
