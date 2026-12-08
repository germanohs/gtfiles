//! Cópia e exclusão nativas no Windows. O caminho rápido abre a pasta uma vez, sem seguir link
//! nem junção, e trabalha dentro dela por nome simples, sem o Windows percorrer o caminho de novo
//! a cada arquivo. É o par de `openat2` + `O_TMPFILE` + `linkat` + `unlinkat` do Linux.
//!
//! O arquivo novo nasce já com o nome final, fechado para os outros programas (ninguém consegue
//! abri-lo incompleto) e marcado para sumir sozinho ao fechar; a marca só é retirada quando a
//! cópia termina. Assim cada arquivo custa uma operação a menos no NTFS do que criar com nome
//! temporário e renomear (medido: 20% a menos por arquivo pequeno), e uma cópia interrompida,
//! mesmo com o programa encerrado à força, não deixa sobra. Onde o sistema de arquivos não sabe
//! retirar a marca (FAT, exFAT), vale o nome temporário + renomear pelo identificador.
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
use crate::platform::windows::fs_ops::{to_wide_long_path, to_wide_null, windows_filetime_to_unix};
use crate::platform::windows::nt;
use std::cell::Cell;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};
use uuid::Uuid;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DELETE_ON_CLOSE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN,
    FILE_OPEN_REPARSE_POINT, FILE_SEQUENTIAL_ONLY,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, MoveFileExW, DELETE, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
    SYNCHRONIZE,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE};

const BUF_SIZE: usize = 1024 * 1024; // 1 MiB, reaproveitado por thread
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
const DIR_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
/// Atributos que a cópia leva da origem.
const COPIED_ATTRIBUTES: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE
    | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

pub type NativeCopier = WindowsNativeCopier;
/// Nome histórico, usado pelos testes de integração nos dois sistemas.
pub type LinuxNativeCopier = WindowsNativeCopier;

/// Copiador nativo do Windows (uma instância por thread).
pub struct WindowsNativeCopier {
    buffer: Vec<u8>,
    /// Pasta de destino do arquivo anterior, ainda aberta: o próximo arquivo da mesma pasta não
    /// abre a pasta de novo.
    dest_dir: Option<File>,
    dest_dir_path: PathBuf,
    /// O sistema de arquivos do destino sabe retirar o "apagar ao fechar"? `None`: ainda não se
    /// sabe (o primeiro arquivo descobre). Um copiador serve a um destino só.
    direct: Option<bool>,
}

/// Arquivo novo e completo que ainda não vale: se não for publicado (`publish_tmpfile`), some ao
/// sair do escopo.
pub struct UnnamedFile {
    file: File,
    /// Nasceu com o nome final e "apagar ao fechar"; senão, com um nome temporário.
    direct: bool,
    published: Cell<bool>,
}

impl Drop for UnnamedFile {
    fn drop(&mut self) {
        if !self.published.get() {
            // Um "somente leitura" copiado da origem não pode impedir a limpeza.
            let _ = nt::delete_by_handle(&self.file, true);
        }
    }
}

/// Cria `name` dentro de `dir` para gravar; nunca abre nem substitui um item que já exista.
fn create_in(dir: &File, name: &[u16], len: u64, share: u32, options: u32) -> io::Result<File> {
    nt::open_relative(
        dir,
        name,
        &nt::Open {
            // `DELETE` é o que permite renomear e apagar pelo identificador depois.
            access: FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES | FILE_READ_ATTRIBUTES | DELETE,
            share,
            disposition: FILE_CREATE,
            options: FILE_NON_DIRECTORY_FILE | FILE_SEQUENTIAL_ONLY | options,
            dont_reparse: true,
            allocation: (len > 0).then_some(len as i64),
        },
    )
}

impl WindowsNativeCopier {
    pub fn new() -> Self {
        Self { buffer: vec![0u8; BUF_SIZE], dest_dir: None, dest_dir_path: PathBuf::new(), direct: None }
    }

    pub fn tmpfile_enabled(&self) -> bool {
        true
    }

    /// A pasta de destino guardada por [`Self::keep_dest_dir`], se for `parent`.
    pub fn take_dest_dir(&mut self, parent: &Path) -> Option<File> {
        if self.dest_dir.is_some() && self.dest_dir_path.as_os_str() == parent.as_os_str() {
            self.dest_dir.take()
        } else {
            None
        }
    }

    pub fn keep_dest_dir(&mut self, parent: &Path, dir: File) {
        if self.dest_dir_path.as_os_str() != parent.as_os_str() {
            self.dest_dir_path.clear();
            self.dest_dir_path.push(parent);
        }
        self.dest_dir = Some(dir);
    }

    /// Copia `src_file` para o arquivo novo `dst_path`, que não pode existir.
    pub fn copy_to_new_file<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dst_path: &Path,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> Result<bool, io::Error>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let mut dst_file = OpenOptions::new().write(true).create_new(true).open(dst_path)?;
        // Reserva o tamanho final de uma vez (menos fragmentação); se não der, a cópia segue igual.
        let _ = dst_file.set_len(src_meta.len);
        self.fill(src_file, src_meta, &mut dst_file, cancel, on_written)?;
        Ok(true)
    }

    /// A mesma cópia, para um arquivo criado dentro de `dir` (aberta por `open_dir_no_symlinks`)
    /// que só passa a valer com `publish_tmpfile`. `AlreadyExists`: o nome `name` já está em uso e
    /// nada foi tocado. `Ok(None)`: não deu para criar o arquivo por aqui e nada foi feito; o
    /// caminho comum tenta e dá a mensagem certa.
    pub fn copy_to_tmpfile<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dir: &File,
        name: &OsStr,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<Option<UnnamedFile>>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let mut unnamed = None;
        if self.direct != Some(false) {
            // Sem compartilhamento: até a cópia terminar, nenhum outro programa abre o arquivo.
            match create_in(dir, &simple_name(name)?, src_meta.len, 0, FILE_DELETE_ON_CLOSE) {
                Ok(file) => {
                    if self.direct.is_none() {
                        // Primeiro arquivo: o sistema de arquivos sabe retirar a marca? Se sabe, este
                        // já fica sem ela (a limpeza de `UnnamedFile` cobre uma falha comum).
                        self.direct = Some(nt::set_delete_on_close(&file, false).is_ok());
                    }
                    let file = UnnamedFile { file, direct: true, published: Cell::new(false) };
                    if self.direct == Some(true) {
                        unnamed = Some(file);
                    }
                    // Senão o arquivo vazio some aqui e a cópia segue pelo nome temporário.
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(err),
                Err(_) => return Ok(None),
            }
        }
        let mut unnamed = match unnamed {
            Some(file) => file,
            None => {
                let temp: Vec<u16> = format!(".gt-{}.tmp", Uuid::new_v4().simple()).encode_utf16().collect();
                let Ok(file) = create_in(dir, &temp, src_meta.len, FILE_SHARE_READ, 0) else {
                    return Ok(None);
                };
                UnnamedFile { file, direct: false, published: Cell::new(false) }
            }
        };
        self.fill(src_file, src_meta, &mut unnamed.file, cancel, on_written)?;
        Ok(Some(unnamed))
    }

    /// Conteúdo, datas e atributos de `src_file` para o arquivo novo e vazio `dst_file`.
    fn fill<F>(
        &mut self,
        src_file: &mut File,
        src_meta: &FileSnapshot,
        dst_file: &mut File,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<()>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        let mut total = 0u64;
        while total < src_meta.len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let want = (src_meta.len - total).min(self.buffer.len() as u64) as usize;
            let read = match src_file.read(&mut self.buffer[..want]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        t!("O arquivo foi truncado durante a cópia.", "The file was truncated during the copy."),
                    ));
                }
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            dst_file.write_all(&self.buffer[..read])?;
            total += read as u64;
            on_written(read as u64)?;
        }
        // Um arquivo que cresceu no meio é pego por quem chama, que confere o tamanho de novo no
        // identificador da origem depois da cópia (`validate_open_source`).
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        // Datas e atributos em uma chamada só, por último: gravar mudaria a data de novo.
        let attributes = src_meta.mode & COPIED_ATTRIBUTES;
        nt::set_basic_info(
            dst_file,
            unix_to_filetime(src_meta.atime_sec, src_meta.atime_nsec),
            unix_to_filetime(src_meta.mtime_sec, src_meta.mtime_nsec),
            if attributes == 0 { FILE_ATTRIBUTE_NORMAL } else { attributes },
        )
    }
}

impl Default for WindowsNativeCopier {
    fn default() -> Self {
        Self::new()
    }
}

fn link_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!("Link ou junção ignorado; não é percorrido.", "Link or junction skipped; it is not traversed."),
    )
}

/// Abre um arquivo de origem em uma chamada só, sem seguir link nem junção, e impede que outro
/// programa grave nele enquanto a cópia lê.
pub fn open_source_guarded(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN)
        .open(path)
        .map_err(|err| match err.raw_os_error() {
            // 32 = em uso por outro processo, 33 = trecho bloqueado por outro processo.
            Some(32 | 33) => io::Error::new(
                io::ErrorKind::PermissionDenied,
                t!("O arquivo de origem está bloqueado por outro processo.", "The source file is locked by another process."),
            ),
            _ => err,
        })?;
    // Com `OPEN_REPARSE_POINT` o que abriu foi o próprio link, se era um: confere no identificador.
    let info = nt::open_info(&file)?;
    if nt::is_link(&file, info.attributes)? {
        return Err(link_error());
    }
    Ok(file)
}

/// Nome simples de um item dentro de uma pasta aberta. As chamadas nativas não passam pela
/// limpeza de nomes do Windows: `\` e `/` sairiam da pasta e `:` viraria um fluxo alternativo.
fn simple_name(name: &OsStr) -> io::Result<Vec<u16>> {
    let wide = nt::wide(name);
    if wide.is_empty() || wide.iter().any(|&unit| matches!(unit, 0 | 0x2F | 0x3A | 0x5C)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, t!("Nome inválido.", "Invalid name.")));
    }
    Ok(wide)
}

/// Componentes comuns de `rel` unidos por `\`. `None` se houver `.`, `..` ou raiz no meio.
fn relative_wide<'a>(parts: impl Iterator<Item = Component<'a>>) -> Option<Vec<u16>> {
    let mut rel = Vec::new();
    for part in parts {
        let Component::Normal(name) = part else {
            return None;
        };
        if !rel.is_empty() {
            rel.push(0x5C);
        }
        rel.extend(name.encode_wide());
    }
    Some(rel)
}

/// Raiz do disco (`C:\`) e o resto do caminho, só para discos locais com letra. Rede, caminhos
/// de dispositivo e caminhos relativos ficam com o caminho comum (`None`).
fn split_local(path: &Path) -> Option<(PathBuf, Vec<u16>)> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    if parts.next() != Some(Component::RootDir) {
        return None;
    }
    let root = PathBuf::from(format!("{}:\\", letter as char));
    let kind = unsafe { GetDriveTypeW(to_wide_null(root.as_os_str()).as_ptr()) };
    if !matches!(kind, DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_RAMDISK) {
        return None;
    }
    Some((root, relative_wide(parts)?))
}

/// Abre uma pasta pelo caminho, só para servir de base às chamadas por nome dentro dela.
fn open_dir_path(path: &Path, flags: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(DIR_ACCESS | SYNCHRONIZE)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags)
        .open(path)
}

/// Abre a pasta `rel` dentro de `root`; link ou junção em qualquer componente faz o sistema recusar.
fn open_dir_in(root: &File, rel: &[u16]) -> io::Result<File> {
    nt::open_relative(
        root,
        rel,
        &nt::Open {
            access: DIR_ACCESS,
            share: SHARE_ALL,
            disposition: FILE_OPEN,
            options: FILE_DIRECTORY_FILE,
            dont_reparse: true,
            allocation: None,
        },
    )
}

/// Abre uma pasta de destino com o Windows recusando link ou junção em QUALQUER componente do
/// caminho (abre a raiz do disco e, a partir dela, o resto com `OBJ_DONT_REPARSE`): uma chamada
/// no lugar de uma consulta por componente, e o que é criado pelo identificador não pode ser
/// desviado por um link trocado depois. `Ok(None)`: não deu para abrir assim (rede, link no
/// caminho, pasta que não existe, sistema sem suporte); o caminho comum confere componente por
/// componente e dá a mensagem certa.
pub fn open_dir_no_symlinks(path: &Path) -> io::Result<Option<File>> {
    let Some((root, rel)) = split_local(path) else {
        return Ok(None);
    };
    let Ok(root) = open_dir_path(&root, 0) else {
        return Ok(None);
    };
    if rel.is_empty() {
        return Ok(Some(root));
    }
    Ok(open_dir_in(&root, &rel).ok())
}

/// Abre a pasta `dir` para apagar dentro dela. Quando `dir` é uma raiz selecionada (`roots`) ou
/// está abaixo de uma, a raiz é aberta pelo caminho (os pais dela podem ser links, como sempre) e
/// o resto é resolvido pelo sistema sem seguir nenhum link: uma pasta trocada por junção depois
/// da varredura não leva a exclusão para outro lugar (erro de link, nenhum arquivo tocado).
/// `Ok(None)`: não deu para abrir assim; vale a exclusão comum, arquivo por arquivo.
pub fn open_dir_beneath(dir: &Path, roots: &[PathBuf]) -> io::Result<Option<File>> {
    if split_local(dir).is_none() {
        return Ok(None);
    }
    let Some(root) = roots.iter().filter(|r| dir.starts_with(r)).max_by_key(|r| r.as_os_str().len()) else {
        // Pasta de um arquivo selecionado sozinho: aberta pelo caminho, como sempre.
        return Ok(open_dir_path(dir, 0).ok());
    };
    let Ok(root_dir) = open_dir_path(root, FILE_FLAG_OPEN_REPARSE_POINT) else {
        return Ok(None);
    };
    let Ok(info) = nt::open_info(&root_dir) else {
        return Ok(None);
    };
    if nt::is_link(&root_dir, info.attributes)? {
        return Err(link_error());
    }
    let Some(rel) = dir.strip_prefix(root).ok().and_then(|rel| relative_wide(rel.components())) else {
        return Ok(None);
    };
    if rel.is_empty() {
        return Ok(Some(root_dir));
    }
    match open_dir_in(&root_dir, &rel) {
        Ok(found) => Ok(Some(found)),
        Err(err) if err.raw_os_error() == Some(nt::ERROR_REPARSE_POINT_ENCOUNTERED) => Err(link_error()),
        Err(_) => Ok(None),
    }
}

/// Cria a pasta `name` dentro de `dir`.
pub fn make_dir_at(dir: &File, name: &OsStr) -> io::Result<()> {
    nt::open_relative(
        dir,
        &simple_name(name)?,
        &nt::Open {
            access: DIR_ACCESS,
            share: SHARE_ALL,
            disposition: FILE_CREATE,
            options: FILE_DIRECTORY_FILE,
            dont_reparse: true,
            allocation: None,
        },
    )
    .map(drop)
}

/// Faz o arquivo pronto valer com o nome `name`, na pasta em que ele foi criado: retira o "apagar
/// ao fechar" de quem já nasceu com o nome final, ou dá o nome final a quem nasceu com nome
/// temporário (atômico, nunca substitui um item existente: `AlreadyExists`).
pub fn publish_tmpfile(file: &UnnamedFile, _dir: &File, name: &OsStr) -> io::Result<()> {
    if file.direct {
        nt::set_delete_on_close(&file.file, false)?;
    } else {
        nt::rename_in_place(&file.file, &simple_name(name)?)?;
    }
    file.published.set(true);
    Ok(())
}

/// Apaga o arquivo `name` de dentro de `dir` se ele ainda é o da varredura (`expected`): uma
/// abertura só, por nome simples; tipo, tamanho, data e atributos são conferidos no próprio
/// identificador, e é por ele que o arquivo é apagado. Nunca uma pasta, nunca através de um
/// link, e um arquivo somente leitura é preservado.
pub fn remove_file_at_checked(dir: &File, name: &OsStr, expected: &FileSnapshot) -> io::Result<()> {
    let file = nt::open_relative(
        dir,
        &simple_name(name)?,
        &nt::Open {
            access: DELETE | FILE_READ_ATTRIBUTES,
            share: SHARE_ALL,
            disposition: FILE_OPEN,
            options: FILE_OPEN_REPARSE_POINT | FILE_NON_DIRECTORY_FILE,
            dont_reparse: false,
            allocation: None,
        },
    )?;
    let info = nt::open_info(&file)?;
    if nt::is_link(&file, info.attributes)? {
        return Err(link_error());
    }
    // O mesmo arquivo da varredura: tamanho, data e, quando a varredura o trouxe, o identificador
    // (um arquivo trocado por outro com o mesmo tamanho e a mesma data também é preservado).
    if info.len != expected.len
        || windows_filetime_to_unix(info.write_time as u64) != (expected.mtime_sec, expected.mtime_nsec)
        || (expected.ino != 0 && nt::file_id(&file).is_some_and(|id| id != expected.ino))
    {
        return Err(io::Error::other(t!(
            "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
            "File changed after the scan. Refresh the list and try again."
        )));
    }
    if info.attributes & FILE_ATTRIBUTE_READONLY != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!("O arquivo é somente leitura e foi preservado.", "The file is read-only and was preserved."),
        ));
    }
    nt::delete_by_handle(&file, false)
}

/// Publica um arquivo pelo caminho, sem substituir um destino que já exista.
pub fn rename_noreplace(src: &Path, dst: &Path) -> io::Result<()> {
    let src_w = to_wide_long_path(src);
    let dst_w = to_wide_long_path(dst);
    // Sem `MOVEFILE_REPLACE_EXISTING` a chamada falha, de forma atômica, se `dst` existe.
    if unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), 0) } == 0 {
        let err = io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(183 | 80)) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, t!("Destino já existe", "Destination already exists")));
        }
        return Err(err);
    }
    Ok(())
}

/// Segundos e nanossegundos desde 1970 para unidades de 100 ns desde 1601.
fn unix_to_filetime(secs: i64, nsecs: i64) -> i64 {
    secs.saturating_mul(10_000_000).saturating_add(nsecs / 100).saturating_add(EPOCH_DIFF_100NS).max(1)
}

pub fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, t!("Operação cancelada.", "Operation canceled."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_round_trip() {
        let ticks = unix_to_filetime(1_700_000_000, 123_456_700);
        assert_eq!(windows_filetime_to_unix(ticks as u64), (1_700_000_000, 123_456_700));
    }

    #[test]
    fn simple_name_refuses_separators_and_streams() {
        assert!(simple_name(OsStr::new("relatório.txt")).is_ok());
        for bad in ["", "a\\b", "a/b", "a:b"] {
            assert!(simple_name(OsStr::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn fast_copy_publishes_and_checked_delete_removes() {
        let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(base.join("orig")).unwrap();
        let src = base.join("orig").join("a.bin");
        std::fs::write(&src, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
        let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());

        let dir = open_dir_no_symlinks(&base).unwrap().expect("pasta local abre pelo caminho rápido");
        make_dir_at(&dir, OsStr::new("dest")).unwrap();
        assert_eq!(make_dir_at(&dir, OsStr::new("dest")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();

        let mut copier = WindowsNativeCopier::new();
        let cancel = CancelToken::default();
        let mut written = 0u64;
        let mut copy = |name: &str| {
            let mut src_file = open_source_guarded(&src).unwrap();
            let unnamed = copier
                .copy_to_tmpfile(&mut src_file, &snapshot, &dest, OsStr::new(name), &cancel, &mut |n| {
                    written += n;
                    Ok(())
                })?
                .expect("arquivo criado dentro da pasta aberta");
            // Antes de publicar ninguém abre o arquivo; se não for publicado, ele some.
            assert!(File::open(base.join("dest").join(name)).is_err());
            if name == "abandonado.bin" {
                return Ok(());
            }
            publish_tmpfile(&unnamed, &dest, OsStr::new(name))
        };
        copy("b.bin").unwrap();
        copy("abandonado.bin").unwrap();
        // O nome em uso não é substituído.
        assert_eq!(copy("b.bin").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(written, 2 * snapshot.len);
        let copied = base.join("dest").join("b.bin");
        assert_eq!(std::fs::read(&copied).unwrap(), std::fs::read(&src).unwrap());
        let copied_snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&copied).unwrap());
        assert!(copied_snapshot.matches_content(&snapshot));
        assert_eq!(std::fs::read_dir(base.join("dest")).unwrap().count(), 1);

        let beneath = open_dir_beneath(&base.join("dest"), std::slice::from_ref(&base)).unwrap().unwrap();
        let mut stale = copied_snapshot;
        stale.len += 1;
        assert!(remove_file_at_checked(&beneath, OsStr::new("b.bin"), &stale).is_err());
        assert!(copied.exists());
        remove_file_at_checked(&beneath, OsStr::new("b.bin"), &copied_snapshot).unwrap();
        assert!(!copied.exists());
        drop((dir, dest, beneath));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
