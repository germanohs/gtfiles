//! Cópia no macOS. O APFS pode clonar os blocos sem copiar os dados. Nos demais
//! volumes a transferência usa um buffer por worker e confere o cancelamento por bloco.
//! Um temporário na própria pasta só recebe o nome final depois da segunda validação.
#[path = "../unix_copier.rs"]
mod unix;
pub use unix::*;

use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

const CHUNK_SIZE: usize = 1024 * 1024;
const STREAMING_CHUNK_SIZE: usize = 8 * CHUNK_SIZE;
const STREAMING_THRESHOLD: u64 = 1 << 30;

fn stream_writes(len: u64, source_dev: u64, dst: &File) -> bool {
    len >= STREAMING_THRESHOLD && dst.metadata().is_ok_and(|d| d.dev() != source_dev)
}

fn transfer_chunk_size(len: u64, source_dev: u64, dst: &File) -> usize {
    // Em transferências grandes entre volumes, evite acumular páginas sujas
    // no cache. Mantenha os blocos usuais se o volume recusar a dica.
    if !stream_writes(len, source_dev, dst) {
        return CHUNK_SIZE;
    }
    // SAFETY: descritor aberto e exclusivo do temporário, argumento inteiro.
    if unsafe { libc::fcntl(dst.as_raw_fd(), libc::F_NOCACHE, 1 as libc::c_int) } == 0 {
        STREAMING_CHUNK_SIZE
    } else {
        CHUNK_SIZE
    }
}

#[derive(Default)]
pub struct NativeCopier {
    buffer: Vec<u8>,
    dest_dir: Option<(PathBuf, File)>,
}

/// O descritor da pasta permite remover o temporário mesmo se a pasta for renomeada.
pub struct PendingFile {
    dir: File,
    name: OsString,
    file: File,
    published: Cell<bool>,
}

impl PendingFile {
    fn still_ours(&self) -> io::Result<bool> {
        let entry = stat_at(&self.dir, &self.name)?;
        let open = self.file.metadata()?;
        Ok(entry.st_dev as u64 == open.dev() && entry.st_ino == open.ino())
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.published.get() && self.still_ours().unwrap_or(false) {
            let _ = unlink_at(&self.dir, &self.name);
        }
    }
}

impl NativeCopier {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tmpfile_enabled(&self) -> bool {
        true
    }

    pub fn take_dest_dir(&mut self, parent: &Path) -> Option<File> {
        let (path, dir) = self.dest_dir.take()?;
        (path == parent).then_some(dir)
    }

    pub fn keep_dest_dir(&mut self, parent: &Path, dir: File) {
        self.dest_dir = Some((parent.to_owned(), dir));
    }

    pub fn copy_to_tmpfile(
        &mut self,
        src: &mut File,
        meta: &FileSnapshot,
        dir: &File,
        _name: &OsStr,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<Option<PendingFile>> {
        let name = format!(".gt-{}.tmp", Uuid::new_v4().simple());
        self.stage(src, meta, dir.try_clone()?, name.into(), cancel, on_written)
            .map(Some)
    }

    /// Na substituição, o motor comum já escolheu o nome temporário e publica a cópia.
    pub fn copy_to_new_file(
        &mut self,
        src: &mut File,
        meta: &FileSnapshot,
        path: &Path,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<bool> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let dir = open_dir(parent)?;
        let staged = self.stage(src, meta, dir, name.into(), cancel, on_written)?;
        staged.published.set(true);
        Ok(true)
    }

    fn stage(
        &mut self,
        src: &File,
        meta: &FileSnapshot,
        dir: File,
        name: OsString,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<PendingFile> {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let (file, cloned) = create_temp(src, meta, &dir, &name)?;
        let staged = PendingFile {
            dir,
            name,
            file,
            published: Cell::new(false),
        };
        let dst = &staged.file;
        if cloned {
            let info = dst.metadata()?;
            if !info.is_file() || info.nlink() != 1 || info.len() != meta.len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    t!(
                        "Clone alterado durante a cópia.",
                        "Clone changed during the copy."
                    ),
                ));
            }
            // O clone já nasceu completo, mas as permissões só são liberadas ao final.
            dst.set_permissions(Permissions::from_mode(0o000))?;
            on_written(meta.len)?;
        } else {
            let chunk_size = transfer_chunk_size(meta.len, meta.dev, dst);
            self.transfer(src, dst, meta.len, chunk_size, cancel, on_written)?;
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            // Inclui as etiquetas do Finder, o recurso de quarentena e resource forks.
            // Uma falha deve impedir que uma operação de mover apague a origem.
            // SAFETY: os dois arquivos estão abertos. O estado opcional pertence ao sistema.
            if unsafe {
                libc::fcopyfile(
                    src.as_raw_fd(),
                    dst.as_raw_fd(),
                    std::ptr::null_mut(),
                    libc::COPYFILE_XATTR,
                )
            } != 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        // O clone já preserva as datas com a precisão nativa do volume.
        if !cloned {
            set_fd_times(
                dst.as_raw_fd(),
                meta.atime_sec,
                meta.atime_nsec,
                meta.mtime_sec,
                meta.mtime_nsec,
            )?;
        }
        dst.set_permissions(Permissions::from_mode(meta.mode & 0o777))?;
        Ok(staged)
    }

    fn transfer(
        &mut self,
        src: &File,
        dst: &File,
        len: u64,
        chunk_size: usize,
        cancel: &CancelToken,
        on_written: &mut impl FnMut(u64) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut offset = 0;
        while offset < len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let count = (len - offset).min(chunk_size as u64) as usize;
            if self.buffer.len() < count {
                self.buffer
                    .try_reserve(count - self.buffer.len())
                    .map_err(io::Error::other)?;
                self.buffer.resize(count, 0);
            }
            let chunk = &mut self.buffer[..count];
            src.read_exact_at(chunk, offset)?;
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            dst.write_all_at(chunk, offset)?;
            offset += count as u64;
            on_written(count as u64)?;
        }
        Ok(())
    }
}

/// Cria por nome simples dentro da pasta já verificada. Nenhum caminho reabre a origem.
fn create_temp(
    src: &File,
    expected: &FileSnapshot,
    dir: &File,
    name: &OsStr,
) -> io::Result<(File, bool)> {
    let c_name = unix::entry_name(name)?;
    let dir_fd = dir.as_raw_fd();
    let meta = src.metadata()?;
    if !meta.is_file() || (meta.dev(), meta.ino()) != (expected.dev, expected.ino) {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura.",
            "File changed after the scan."
        )));
    }
    // Um clone imutável não poderia ser limpo após cancelamento. Um clone sem leitura
    // para o dono não poderia ser reaberto. Esses casos seguem pelo fluxo normal.
    let locked = libc::UF_IMMUTABLE | libc::SF_IMMUTABLE | libc::UF_APPEND | libc::SF_APPEND;
    if meta.st_flags() & locked == 0 && meta.mode() & 0o400 != 0 && meta.mode() & 0o6000 == 0 {
        const CLONE_NOOWNERCOPY: u32 = 2; // <sys/clonefile.h>
        // SAFETY: descritores válidos e nome NUL-terminado. O clone nunca substitui um arquivo.
        if unsafe {
            libc::fclonefileat(src.as_raw_fd(), dir_fd, c_name.as_ptr(), CLONE_NOOWNERCOPY)
        } == 0
        {
            // SAFETY: apenas o nome do clone, sem seguir links ou bloquear em FIFO.
            let fd = unsafe {
                libc::openat(
                    dir_fd,
                    c_name.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
                )
            };
            if fd < 0 {
                let err = io::Error::last_os_error();
                let _ = unlink_at(dir, name);
                return Err(err);
            }
            // SAFETY: openat entregou um descritor novo e válido.
            return Ok((unsafe { File::from_raw_fd(fd) }, true));
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::AlreadyExists {
            return Err(err);
        }
    }
    // SAFETY: O_EXCL recusa qualquer entrada existente. O modo 000 mantém o arquivo
    // fechado para leitura durante a escrita em volumes com permissões POSIX.
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let fd = unsafe { libc::openat(dir_fd, c_name.as_ptr(), flags, 0o000 as libc::c_int) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: o descritor retornado passa a pertencer ao File.
    Ok((unsafe { File::from_raw_fd(fd) }, false))
}

fn open_dir(path: &Path) -> io::Result<File> {
    if path.components().any(|c| c == Component::ParentDir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY | libc::O_CLOEXEC)
        .open(path)
}

pub fn open_dir_no_symlinks(path: &Path) -> io::Result<Option<File>> {
    open_dir(path).map(Some)
}

pub fn open_dir_beneath(path: &Path, roots: &[PathBuf]) -> io::Result<Option<File>> {
    // Pasta da seleção ou pasta-mãe de um arquivo escolhido individualmente.
    if !roots
        .iter()
        .any(|root| path.starts_with(root) || root.parent() == Some(path))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // O_NOFOLLOW_ANY recusa links até nos componentes anteriores à raiz selecionada.
    open_dir_no_symlinks(path)
}

pub fn publish_tmpfile(staged: &PendingFile, dir: &File, name: &OsStr) -> io::Result<()> {
    let src = unix::entry_name(&staged.name)?;
    let dst = unix::entry_name(name)?;
    if staged.published.get() || !staged.still_ours()? {
        return Err(io::Error::other(t!(
            "Temporário alterado.",
            "Temporary file changed."
        )));
    }
    // SAFETY: ambos os nomes são componentes simples e os descritores estão abertos.
    let result = unsafe {
        libc::renameatx_np(
            staged.dir.as_raw_fd(),
            src.as_ptr(),
            dir.as_raw_fd(),
            dst.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    staged.published.set(true);
    Ok(())
}

pub fn rename_noreplace(src: &Path, dst: &Path) -> io::Result<()> {
    let src = path_to_cstring(src)?;
    let dst = path_to_cstring(dst)?;
    // SAFETY: os dois caminhos são válidos durante a chamada. Sem fallback que sobrescreva.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn cancelled_copy_cleans_staging_and_preserves_the_input() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let src = root.join("origem");
        let target = root.join("destino");
        fs::write(&src, b"ab").unwrap();
        let snapshot = FileSnapshot::from_metadata(&fs::metadata(&src).unwrap());
        let mut reader = open_source_guarded(&src, &snapshot).unwrap();
        let token = CancelToken::new();
        let result = NativeCopier::new().copy_to_new_file(
            &mut reader,
            &snapshot,
            &target,
            &token,
            &mut |_| {
                token.cancel();
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read(&src).unwrap(), b"ab");
        assert!(!target.exists());
    }

    #[test]
    fn cancelling_after_first_block_removes_partial_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let target = root.join("destino");
        let mut reader = tempfile::tempfile_in(&root).unwrap();
        reader.set_len(CHUNK_SIZE as u64 + 1).unwrap();
        // O descritor permanece aberto. Sem leitura para o dono, create_temp
        // não tenta clonar o arquivo, mesmo em um único volume APFS.
        reader
            .set_permissions(Permissions::from_mode(0o200))
            .unwrap();
        let snapshot = FileSnapshot::from_metadata(&reader.metadata().unwrap());
        let token = CancelToken::new();
        let mut progress = Vec::new();
        let result = NativeCopier::new().copy_to_new_file(
            &mut reader,
            &snapshot,
            &target,
            &token,
            &mut |n| {
                progress.push(n);
                token.cancel();
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(progress, [CHUNK_SIZE as u64]);
        assert!(!target.exists());
        assert_eq!(reader.metadata().unwrap().len(), snapshot.len);
    }

    #[test]
    fn streaming_is_limited_to_large_cross_volume_writes() {
        let dst = tempfile::tempfile().unwrap();
        let dev = dst.metadata().unwrap().dev();
        let other = dev.wrapping_add(1);
        assert!(!stream_writes(STREAMING_THRESHOLD - 1, other, &dst));
        assert!(!stream_writes(STREAMING_THRESHOLD, dev, &dst));
        assert!(stream_writes(STREAMING_THRESHOLD, other, &dst));
        assert!(stream_writes(u64::MAX, other, &dst));
        assert_eq!(
            transfer_chunk_size(STREAMING_THRESHOLD, dev, &dst),
            CHUNK_SIZE
        );
        assert_eq!(
            transfer_chunk_size(STREAMING_THRESHOLD - 1, other, &dst),
            CHUNK_SIZE
        );
    }

    #[test]
    fn fallback_checks_cancellation_and_exact_length() {
        for chunk_size in [CHUNK_SIZE, STREAMING_CHUNK_SIZE] {
            check_transfer(chunk_size);
        }
    }

    fn check_transfer(chunk_size: usize) {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let mut data = vec![7; chunk_size + 31];
        data[chunk_size..].fill(9);
        src.write_all_at(&data, 0).unwrap();
        let mut copier = NativeCopier::new();
        let token = CancelToken::new();
        let result = copier.transfer(
            &src,
            &dst,
            data.len() as u64,
            chunk_size,
            &token,
            &mut |n| {
                assert_eq!(n, chunk_size as u64);
                token.cancel();
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(dst.metadata().unwrap().len(), chunk_size as u64);
        let mut written = 0;
        copier
            .transfer(
                &src,
                &dst,
                data.len() as u64,
                chunk_size,
                &CancelToken::new(),
                &mut |n| {
                    written += n;
                    Ok(())
                },
            )
            .unwrap();
        let mut actual = vec![0; data.len()];
        dst.read_exact_at(&mut actual, 0).unwrap();
        assert_eq!(written, data.len() as u64);
        assert_eq!(actual, data);
    }

    #[test]
    fn truncated_input_never_counts_an_incomplete_block() {
        let src = tempfile::tempfile().unwrap();
        let dst = tempfile::tempfile().unwrap();
        let block = STREAMING_CHUNK_SIZE as u64;
        src.set_len(block + 1).unwrap();
        let mut written = 0;
        let result = NativeCopier::new().transfer(
            &src,
            &dst,
            block + 2,
            STREAMING_CHUNK_SIZE,
            &CancelToken::new(),
            &mut |n| {
                written += n;
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(written, block);
        assert_eq!(dst.metadata().unwrap().len(), block);
    }

    #[test]
    fn intermediate_links_and_non_leaf_names_are_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("real/sub")).unwrap();
        symlink(root.join("real"), root.join("atalho")).unwrap();
        assert!(open_dir_no_symlinks(&root.join("atalho/sub")).is_err());
        let dir = open_dir(&root.join("real")).unwrap();
        assert!(make_dir_at(&dir, OsStr::new("../fora")).is_err());
        assert!(!root.join("fora").exists());
    }

    #[test]
    fn copy_keeps_extended_attributes_and_has_independent_data() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("original");
        let target = root.join("destino");
        fs::write(&path, b"abc").unwrap();
        let mut reader = File::options().read(true).write(true).open(&path).unwrap();
        let name = c"br.gt.Files.test";
        let value = b"tag-123";
        // SAFETY: nome terminado em NUL, arquivo do teste e tamanho exato do valor.
        let result = unsafe {
            libc::fsetxattr(
                reader.as_raw_fd(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        };
        assert_eq!(result, 0);
        let snapshot = FileSnapshot::from_metadata(&reader.metadata().unwrap());
        NativeCopier::new()
            .copy_to_new_file(
                &mut reader,
                &snapshot,
                &target,
                &CancelToken::new(),
                &mut |_| Ok(()),
            )
            .unwrap();
        let destination = File::open(&target).unwrap();
        let mut actual = [0u8; 7];
        // SAFETY: destino aberto e buffer de saída gravável com o tamanho indicado.
        let count = unsafe {
            libc::fgetxattr(
                destination.as_raw_fd(),
                name.as_ptr(),
                actual.as_mut_ptr().cast(),
                actual.len(),
                0,
                0,
            )
        };
        assert_eq!(count, value.len() as isize);
        assert_eq!(&actual, value);
        fs::write(&target, b"xyz").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"abc");
    }
}
