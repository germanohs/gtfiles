//! Cópia e exclusão nativas no Windows. O caminho rápido abre a pasta uma vez, sem seguir link
//! nem junção, e trabalha dentro dela por nome simples, sem o Windows percorrer o caminho de novo
//! a cada arquivo. É o par de `openat2` + `O_TMPFILE` + `linkat` + `unlinkat` do Linux.
//!
//! O arquivo novo nasce já com o nome final, fechado para os outros programas (ninguém consegue
//! abri-lo incompleto) e marcado para sumir sozinho ao fechar; a marca só é retirada quando a
//! cópia termina. Assim cada arquivo custa uma operação a menos no NTFS do que criar com nome
//! temporário e renomear (medido: 20% a menos por arquivo pequeno), e uma cópia interrompida,
//! mesmo com o programa encerrado à força, não deixa sobra (uma queda de energia pode deixar: a
//! marca vive na memória). Onde o sistema de arquivos não sabe retirar a marca (FAT, exFAT), vale
//! o nome temporário + renomear pelo identificador.
mod entries;
mod streams;

use std::cell::Cell;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use uuid::Uuid;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DELETE_ON_CLOSE, FILE_NO_INTERMEDIATE_BUFFERING, FILE_NON_DIRECTORY_FILE,
    FILE_SEQUENTIAL_ONLY,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_SEQUENTIAL_SCAN, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
    ReOpenFile, SYNCHRONIZE,
};

use self::entries::simple_name;
pub use self::entries::{
    make_dir_at, open_dir_beneath, open_dir_no_symlinks, open_source_guarded,
    remove_file_at_checked, rename_noreplace,
};
pub(crate) use self::entries::{on_local_disk, remove_directory_at};
use super::nt;
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
pub use crate::platform::files::cancelled_error;

const BUF_SIZE: usize = 1024 * 1024; // 1 MiB, reaproveitado por thread
/// A partir deste tamanho o arquivo é lido e gravado sem passar pelo cache do Windows, em blocos
/// grandes. Num arquivo enorme a cópia fica numa thread só, e o cache passa a atrasar: copia cada
/// byte duas vezes na memória e, quando enche, segura a gravação. Medido na VM com um arquivo de
/// 4,3 GB no mesmo disco: 0,94 s sem cache contra 1,82 s com cache e 1,31 s do `CopyFile2`.
/// Com muitos arquivos de 100 MiB copiados em paralelo o cache absorve a gravação, e sem ele a
/// cópia não ganhou nada e às vezes perdeu (40 arquivos: 0,65 a 0,93 s com cache, 0,89 s sem).
/// Por isso o limite fica alto: 1,5 GB copiou em 0,32 s contra 0,58 s.
const UNBUFFERED_MIN: u64 = 1024 * 1024 * 1024;
const UNBUFFERED_BLOCK: usize = 16 * 1024 * 1024;
/// Sem cache, endereço, posição e tamanho de cada leitura e gravação são múltiplos do setor.
const SECTOR: usize = 4096;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
/// Atributos que a cópia leva da origem.
const COPIED_ATTRIBUTES: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE
    | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

pub type NativeCopier = WindowsNativeCopier;

/// Copiador nativo do Windows (uma instância por thread).
pub struct WindowsNativeCopier {
    buffer: Vec<u8>,
    pub(in crate::platform) dest_dir: crate::platform::files::DestinationDir,
    /// O sistema de arquivos do destino sabe retirar o "apagar ao fechar"? `None`: ainda não se
    /// sabe (um arquivo vazio à parte descobre). Um copiador serve a um destino só.
    direct: Option<bool>,
    /// Bloco da listagem de fluxos alternativos, reaproveitado de um arquivo para o outro.
    streams: Vec<u64>,
    /// Bloco da cópia sem cache; só existe depois do primeiro arquivo grande.
    big: Vec<u8>,
}

/// Arquivo novo e completo que ainda não vale: se não for publicado (`publish_tmpfile`), some ao
/// sair do escopo.
pub struct UnnamedFile {
    file: File,
    /// Nasceu com o nome final e "apagar ao fechar"; senão, com um nome temporário.
    direct: bool,
    published: Cell<bool>,
}

impl UnnamedFile {
    fn new(file: File, direct: bool) -> Self {
        Self {
            file,
            direct,
            published: Cell::new(false),
        }
    }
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

fn temp_name() -> Vec<u16> {
    format!(".gt-{}.tmp", Uuid::new_v4().simple())
        .encode_utf16()
        .collect()
}

impl WindowsNativeCopier {
    pub fn new() -> Self {
        Self {
            buffer: vec![0u8; BUF_SIZE],
            dest_dir: Default::default(),
            direct: None,
            streams: vec![0u64; 128],
            big: Vec::new(),
        }
    }

    pub fn tmpfile_enabled(&self) -> bool {
        true
    }

    /// Copia para um arquivo criado dentro de `dir` (aberta por `open_dir_no_symlinks`)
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
        if self.direct.is_none() {
            // O sistema de arquivos sabe retirar a marca? Quem descobre é um arquivo vazio à parte,
            // que some em seguida: assim nenhum arquivo de verdade fica sem a marca durante a cópia.
            let Ok(file) = create_in(dir, &temp_name(), 0, 0, FILE_DELETE_ON_CLOSE) else {
                return Ok(None);
            };
            self.direct = Some(nt::set_delete_on_close(&file, false).is_ok());
            drop(UnnamedFile::new(file, true));
        }
        let direct = self.direct == Some(true);
        // Onde não dá para copiar sem cache, segue o caminho de sempre, do começo.
        if direct
            && src_meta.len >= UNBUFFERED_MIN
            && let Some(file) =
                self.copy_unbuffered(src_file, src_meta, dir, name, cancel, on_written)?
        {
            return Ok(Some(file));
        }
        let mut unnamed = if direct {
            // Sem compartilhamento: até a cópia terminar, nenhum outro programa abre o arquivo.
            match create_in(
                dir,
                &simple_name(name)?,
                src_meta.len,
                0,
                FILE_DELETE_ON_CLOSE,
            ) {
                Ok(file) => UnnamedFile::new(file, true),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(err),
                Err(_) => return Ok(None),
            }
        } else {
            // Sem compartilhamento também aqui: o nome temporário aparece na pasta, mas
            // ninguém abre o arquivo pela metade.
            let Ok(file) = create_in(dir, &temp_name(), src_meta.len, 0, 0) else {
                return Ok(None);
            };
            UnnamedFile::new(file, false)
        };
        self.fill(src_file, src_meta, &mut unnamed.file, cancel, on_written)?;
        Ok(Some(unnamed))
    }

    /// Conteúdo, datas e atributos de `src_file` para o arquivo novo e vazio `dst_file`.
    pub(in crate::platform) fn fill<F>(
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
        crate::platform::files::copy_buffered(
            src_file,
            dst_file,
            src_meta.len,
            &mut self.buffer,
            cancel,
            on_written,
        )?;
        self.finish(src_file, src_meta, dst_file, cancel)
    }

    /// Cópia sem cache de um arquivo grande para dentro de `dir`. `Ok(None)`: este disco ou esta
    /// origem não aceita (setor maior que 4 KiB, sistema de arquivos sem suporte); nada ficou para
    /// trás e nenhum progresso foi contado, então o caminho com cache pode começar do zero.
    fn copy_unbuffered<F>(
        &mut self,
        src_file: &File,
        src_meta: &FileSnapshot,
        dir: &File,
        name: &OsStr,
        cancel: &CancelToken,
        on_written: &mut F,
    ) -> io::Result<Option<UnnamedFile>>
    where
        F: FnMut(u64) -> Result<(), io::Error>,
    {
        // O mesmo arquivo já aberto e conferido, por um segundo identificador sem cache.
        // SAFETY: `src_file` está aberto.
        let raw = unsafe {
            ReOpenFile(
                src_file.as_raw_handle(),
                FILE_READ_DATA | SYNCHRONIZE,
                FILE_SHARE_READ,
                FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN,
            )
        };
        if raw.is_null() || raw as isize == -1 {
            return Ok(None);
        }
        // SAFETY: o identificador acabou de ser aberto e passa a pertencer ao File.
        let mut src = unsafe { File::from_raw_handle(raw) };
        let options = FILE_DELETE_ON_CLOSE | FILE_NO_INTERMEDIATE_BUFFERING;
        let unnamed = match create_in(dir, &simple_name(name)?, src_meta.len, 0, options) {
            Ok(file) => UnnamedFile::new(file, true),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(err),
            Err(_) => return Ok(None),
        };
        if self.big.is_empty() {
            self.big = vec![0u8; UNBUFFERED_BLOCK + SECTOR];
        }
        let start = self.big.as_ptr().align_offset(SECTOR);
        let block = &mut self.big[start..start + UNBUFFERED_BLOCK];
        let mut total = 0u64;
        while total < src_meta.len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let expected = (src_meta.len - total).min(UNBUFFERED_BLOCK as u64) as usize;
            match copy_block(&mut src, &unnamed.file, block, expected) {
                Ok(()) => {}
                // Falhou logo no primeiro bloco (disco que quer outro alinhamento, pasta compactada):
                // ainda dá para recomeçar pelo caminho com cache, que dá a mensagem certa se o
                // problema for outro.
                Err(_) if total == 0 => return Ok(None),
                Err(err) => return Err(err),
            }
            total += expected as u64;
            on_written(expected as u64)?;
        }
        unnamed.file.set_len(src_meta.len)?;
        self.finish(src_file, src_meta, &unnamed.file, cancel)?;
        Ok(Some(unnamed))
    }

    /// Fluxos alternativos, datas e atributos de `src_file` para `dst_file`, já com o conteúdo.
    fn finish(
        &mut self,
        src_file: &File,
        src_meta: &FileSnapshot,
        dst_file: &File,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        // Um arquivo que cresceu no meio é pego por quem chama, que confere o tamanho de novo no
        // identificador da origem depois da cópia (`validate_open_source`).
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        self.copy_named_streams(src_file, dst_file, cancel)?;
        // Datas e atributos em uma chamada só, por último: gravar mudaria a data de novo.
        let attributes = match src_meta.mode & COPIED_ATTRIBUTES {
            0 => FILE_ATTRIBUTE_NORMAL,
            copied => copied,
        };
        let atime = unix_to_filetime(src_meta.atime_sec, src_meta.atime_nsec);
        let mtime = unix_to_filetime(src_meta.mtime_sec, src_meta.mtime_nsec);
        match nt::set_basic_info(dst_file, atime, mtime, attributes) {
            // 87 = parâmetro inválido: FAT e exFAT só guardam datas de 1980 a 2107. Fora disso vale
            // a data mais próxima (com um dia de folga, porque a FAT guarda hora local).
            Err(err) if err.raw_os_error() == Some(87) => {
                let fat = |time: i64| {
                    time.clamp(
                        unix_to_filetime(315_619_200, 0),
                        unix_to_filetime(4_354_646_400, 0),
                    )
                };
                nt::set_basic_info(dst_file, fat(atime), fat(mtime), attributes)
            }
            done => done,
        }
    }
}

/// Um bloco da cópia sem cache. `block` está alinhado; `expected` só não fecha um setor no fim do
/// arquivo.
fn copy_block(src: &mut File, mut dst: &File, block: &mut [u8], expected: usize) -> io::Result<()> {
    let padded = expected.next_multiple_of(SECTOR);
    let mut read = 0;
    // Sem cache, só a leitura que chega ao fim do arquivo vem menor que o pedido.
    while read < expected {
        match src.read(&mut block[read..padded]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
        if !read.is_multiple_of(SECTOR) {
            break;
        }
    }
    if read < expected {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            t!(
                "O arquivo foi truncado durante a cópia.",
                "The file was truncated during the copy."
            ),
        ));
    }
    // O último bloco vai arredondado até o setor; o tamanho certo é acertado no fim.
    block[expected..padded].fill(0);
    dst.write_all(&block[..padded])
}

impl Default for WindowsNativeCopier {
    fn default() -> Self {
        Self::new()
    }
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

/// Segundos e nanossegundos desde 1970 para unidades de 100 ns desde 1601.
fn unix_to_filetime(secs: i64, nsecs: i64) -> i64 {
    secs.saturating_mul(10_000_000)
        .saturating_add(nsecs / 100)
        .saturating_add(EPOCH_DIFF_100NS)
        .max(1)
}

#[cfg(test)]
mod tests;
