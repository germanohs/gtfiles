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
use crate::core::file_snapshot::FileSnapshot;
use crate::core::operation_progress::CancelToken;
pub use crate::platform::files::cancelled_error;
use crate::platform::windows::fs_ops::{to_wide_long_path, to_wide_null, windows_filetime_to_unix};
use crate::platform::windows::nt;
use std::cell::Cell;
use std::ffi::{OsStr, c_void};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use uuid::Uuid;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DELETE_ON_CLOSE, FILE_DIRECTORY_FILE, FILE_NO_INTERMEDIATE_BUFFERING,
    FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_SEQUENTIAL_ONLY,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_NO_BUFFERING,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_SEQUENTIAL_SCAN, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_STREAM_INFO, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FileStreamInfo,
    GetDriveTypeW, GetFileInformationByHandleEx, MoveFileExW, ReOpenFile, SYNCHRONIZE,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE};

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
const DIR_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
/// Atributos que a cópia leva da origem.
const COPIED_ATTRIBUTES: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE
    | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED;
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
/// Etiquetas de itens cujo conteúdo não está no arquivo: atalho de aplicativo da loja, socket e
/// os arquivos especiais do WSL (FIFO e dispositivos). Copiá-los daria um arquivo vazio.
const SPECIAL_TAGS: [u32; 5] = [
    0x8000_001B,
    0x8000_0023,
    0x8000_0024,
    0x8000_0025,
    0x8000_0026,
];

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
            let probe: Vec<u16> = format!(".gt-{}.tmp", Uuid::new_v4().simple())
                .encode_utf16()
                .collect();
            let Ok(file) = create_in(dir, &probe, 0, 0, FILE_DELETE_ON_CLOSE) else {
                return Ok(None);
            };
            self.direct = Some(nt::set_delete_on_close(&file, false).is_ok());
            drop(UnnamedFile {
                file,
                direct: true,
                published: Cell::new(false),
            });
        }
        if self.direct == Some(true) && src_meta.len >= UNBUFFERED_MIN {
            match self.copy_unbuffered(src_file, src_meta, dir, name, cancel, on_written) {
                Ok(Some(file)) => return Ok(Some(file)),
                // Aqui não dá para copiar sem cache: segue o caminho de sempre, do começo.
                Ok(None) => {}
                Err(err) => return Err(err),
            }
        }
        let mut unnamed = None;
        if self.direct == Some(true) {
            // Sem compartilhamento: até a cópia terminar, nenhum outro programa abre o arquivo.
            match create_in(
                dir,
                &simple_name(name)?,
                src_meta.len,
                0,
                FILE_DELETE_ON_CLOSE,
            ) {
                Ok(file) => {
                    unnamed = Some(UnnamedFile {
                        file,
                        direct: true,
                        published: Cell::new(false),
                    })
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(err),
                Err(_) => return Ok(None),
            }
        }
        let mut unnamed = match unnamed {
            Some(file) => file,
            None => {
                let temp: Vec<u16> = format!(".gt-{}.tmp", Uuid::new_v4().simple())
                    .encode_utf16()
                    .collect();
                // Sem compartilhamento também aqui: o nome temporário aparece na pasta, mas
                // ninguém abre o arquivo pela metade.
                let Ok(file) = create_in(dir, &temp, src_meta.len, 0, 0) else {
                    return Ok(None);
                };
                UnnamedFile {
                    file,
                    direct: false,
                    published: Cell::new(false),
                }
            }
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
        let mut src = unsafe { File::from_raw_handle(raw) };
        let options = FILE_DELETE_ON_CLOSE | FILE_NO_INTERMEDIATE_BUFFERING;
        let unnamed = match create_in(dir, &simple_name(name)?, src_meta.len, 0, options) {
            Ok(file) => UnnamedFile {
                file,
                direct: true,
                published: Cell::new(false),
            },
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Err(err),
            Err(_) => return Ok(None),
        };
        if self.big.is_empty() {
            self.big = vec![0u8; UNBUFFERED_BLOCK + SECTOR];
        }
        let start = self.big.as_ptr().align_offset(SECTOR);
        let block = &mut self.big[start..start + UNBUFFERED_BLOCK];
        let mut dst = &unnamed.file;
        let mut total = 0u64;
        while total < src_meta.len {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let expected = (src_meta.len - total).min(UNBUFFERED_BLOCK as u64) as usize;
            let padded = expected.next_multiple_of(SECTOR);
            let io = (|| {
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
            })();
            match io {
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

    /// Leva os fluxos alternativos de dados da origem (a marca de "veio da internet", por
    /// exemplo), como o Explorador e o robocopy levam. Onde a origem não os lista ou o destino não
    /// os guarda (FAT, exFAT), a cópia segue só com o conteúdo, como a cópia do próprio Windows.
    fn copy_named_streams(
        &mut self,
        src: &File,
        dst: &File,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        const MAIN: [u16; 7] = [0x3A, 0x3A, 0x24, 0x44, 0x41, 0x54, 0x41]; // "::$DATA"
        const NAME_OFFSET: usize = std::mem::offset_of!(FILE_STREAM_INFO, StreamName);
        const ERROR_MORE_DATA: i32 = 234;
        let mut block = std::mem::take(&mut self.streams);
        let listed = loop {
            let bytes = block.len() * 8;
            if unsafe {
                GetFileInformationByHandleEx(
                    src.as_raw_handle(),
                    FileStreamInfo,
                    block.as_mut_ptr() as *mut c_void,
                    bytes as u32,
                )
            } != 0
            {
                break true;
            }
            // Qualquer outra falha: este sistema de arquivos não lista fluxos (ou o arquivo não tem nenhum).
            if io::Error::last_os_error().raw_os_error() != Some(ERROR_MORE_DATA)
                || bytes >= 1024 * 1024
            {
                break false;
            }
            block.resize(block.len() * 4, 0);
        };
        let bytes = block.len() * 8;
        let mut result = Ok(());
        let mut offset = 0usize;
        while listed && offset.is_multiple_of(8) && offset + size_of::<FILE_STREAM_INFO>() <= bytes
        {
            // SAFETY: o registro inteiro está dentro do bloco e alinhado em 8 bytes (conferido
            // acima); o nome, que vem logo após o registro, é conferido antes de ser lido.
            let (next, name) = unsafe {
                let record = (block.as_ptr() as *const u8).add(offset) as *const FILE_STREAM_INFO;
                let length = (*record).StreamNameLength as usize;
                if offset + NAME_OFFSET + length > bytes {
                    break;
                }
                let name = std::slice::from_raw_parts(
                    std::ptr::addr_of!((*record).StreamName) as *const u16,
                    length / 2,
                );
                ((*record).NextEntryOffset as usize, name)
            };
            if name != MAIN {
                result = self.copy_stream(src, dst, name, cancel);
            }
            if next == 0 || result.is_err() {
                break;
            }
            offset += next;
        }
        self.streams = block;
        result
    }

    /// Copia o fluxo `name` (`:nome:$DATA`) de um arquivo aberto para o outro.
    fn copy_stream(
        &mut self,
        src: &File,
        dst: &File,
        name: &[u16],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let open = |file: &File, access: u32, share: u32, disposition: u32| {
            let options = FILE_NON_DIRECTORY_FILE | FILE_SEQUENTIAL_ONLY;
            nt::open_relative(
                file,
                name,
                &nt::Open {
                    access,
                    share,
                    disposition,
                    options,
                    dont_reparse: false,
                    allocation: None,
                },
            )
        };
        let mut from = open(src, FILE_READ_DATA, FILE_SHARE_READ, FILE_OPEN)?;
        let mut to = match open(dst, FILE_WRITE_DATA, SHARE_ALL, FILE_CREATE) {
            Ok(to) => to,
            // O destino não guarda fluxos alternativos (123 = nome inválido; 87, 50 e 1 = sem suporte).
            Err(err) if matches!(err.raw_os_error(), Some(123 | 87 | 50 | 1)) => return Ok(()),
            Err(err) => return Err(err),
        };
        loop {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            match from.read(&mut self.buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => to.write_all(&self.buffer[..read])?,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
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
        t!(
            "Link ou junção ignorado; não é percorrido.",
            "Link or junction skipped; it is not traversed."
        ),
    )
}

fn changed_error() -> io::Error {
    io::Error::other(t!(
        "Arquivo alterado depois da varredura. Atualize a lista e tente novamente.",
        "File changed after the scan. Refresh the list and try again."
    ))
}

/// Abre o arquivo de origem que a varredura viu (`expected`), sem seguir link nem junção, e impede
/// que outro programa grave nele enquanto a cópia lê. Confere no próprio identificador que não é
/// um link e que é o mesmo arquivo: uma pasta-mãe trocada por junção depois da varredura levaria
/// a outro arquivo, com outro identificador.
pub fn open_source_guarded(path: &Path, expected: &FileSnapshot) -> io::Result<File> {
    let open = |flags: u32| {
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(flags | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)
            .map_err(|err| match err.raw_os_error() {
                // 32 = em uso por outro processo, 33 = trecho bloqueado por outro processo.
                Some(32 | 33) => io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    t!(
                        "O arquivo de origem está bloqueado por outro processo.",
                        "The source file is locked by another process."
                    ),
                ),
                _ => err,
            })
    };
    // Com `OPEN_REPARSE_POINT` o que abre é o próprio link, se for um.
    let file = open(FILE_FLAG_OPEN_REPARSE_POINT)?;
    let info = nt::open_info(&file)?;
    if info.is_link() {
        return Err(link_error());
    }
    if expected.ino != 0 && info.file_id.is_some_and(|id| id != expected.ino) {
        return Err(changed_error());
    }
    if info.attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(file);
    }
    if SPECIAL_TAGS.contains(&info.reparse_tag) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Arquivo especial (atalho de aplicativo, socket ou dispositivo) ignorado.",
                "Special file (app alias, socket or device) skipped."
            ),
        ));
    }
    // Os outros pontos de nova análise (deduplicação, arquivamento) só entregam o conteúdo de
    // verdade a uma abertura comum; a primeira fica aberta para garantir que é o mesmo arquivo.
    let real = open(0)?;
    if info.file_id.is_none() || nt::open_info(&real)?.file_id != info.file_id {
        return Err(changed_error());
    }
    Ok(real)
}

/// Nome simples de um item dentro de uma pasta aberta. As chamadas nativas não passam pela
/// limpeza de nomes do Windows: `\` e `/` sairiam da pasta e `:` viraria um fluxo alternativo.
fn simple_name(name: &OsStr) -> io::Result<Vec<u16>> {
    let wide = nt::wide(name);
    if wide.is_empty()
        || wide
            .iter()
            .any(|&unit| matches!(unit, 0 | 0x2F | 0x3A | 0x5C))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!("Nome inválido.", "Invalid name."),
        ));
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

/// O caminho está em um disco local com letra? Só aí o identificador de arquivo é levado em
/// conta: em rede cada servidor numera do seu jeito, e o número da listagem pode não ser o do
/// arquivo aberto (o que faria recusar arquivos que não mudaram).
pub(crate) fn on_local_disk(path: &Path) -> bool {
    split_local(path).is_some()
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
/// da varredura não leva a exclusão para outro lugar (erro de link, nenhum arquivo tocado), e
/// uma pasta que sumiu ou não abre também é erro. `Ok(None)`: aqui não há como abrir assim
/// (rede, sistema sem suporte); vale a exclusão comum, arquivo por arquivo.
pub fn open_dir_beneath(dir: &Path, roots: &[PathBuf]) -> io::Result<Option<File>> {
    if split_local(dir).is_none() {
        return Ok(None);
    }
    let Some(root) = roots
        .iter()
        .filter(|r| dir.starts_with(r))
        .max_by_key(|r| r.as_os_str().len())
    else {
        // Pasta de um arquivo selecionado sozinho: aberta pelo caminho, como sempre.
        return Ok(open_dir_path(dir, 0).ok());
    };
    let root_dir = open_dir_path(root, FILE_FLAG_OPEN_REPARSE_POINT)?;
    if nt::open_info(&root_dir)?.is_link() {
        return Err(link_error());
    }
    let Some(rel) = dir
        .strip_prefix(root)
        .ok()
        .and_then(|rel| relative_wide(rel.components()))
    else {
        return Ok(None);
    };
    if rel.is_empty() {
        return Ok(Some(root_dir));
    }
    match open_dir_in(&root_dir, &rel) {
        Ok(found) => Ok(Some(found)),
        Err(err) if err.raw_os_error() == Some(nt::ERROR_REPARSE_POINT_ENCOUNTERED) => {
            Err(link_error())
        }
        // 87, 50 e 1: o sistema não conhece a abertura que recusa links.
        Err(err) if matches!(err.raw_os_error(), Some(87 | 50 | 1)) => Ok(None),
        Err(err) => Err(err),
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

/// Abre o item por nome simples na pasta já conferida e recusa links e junções.
fn open_for_delete(dir: &File, name: &OsStr, kind: u32) -> io::Result<(File, nt::OpenInfo)> {
    let file = nt::open_relative(
        dir,
        &simple_name(name)?,
        &nt::Open {
            access: DELETE | FILE_READ_ATTRIBUTES,
            share: SHARE_ALL,
            disposition: FILE_OPEN,
            options: FILE_OPEN_REPARSE_POINT | kind,
            dont_reparse: false,
            allocation: None,
        },
    )?;
    let info = nt::open_info(&file)?;
    if info.is_link() {
        return Err(link_error());
    }
    Ok((file, info))
}

/// Apaga a pasta vazia pelo identificador, sem percorrer os ancestrais outra vez.
pub(crate) fn remove_directory_at(dir: &File, name: &OsStr) -> io::Result<()> {
    let (folder, _) = open_for_delete(dir, name, FILE_DIRECTORY_FILE)?;
    nt::delete_by_handle(&folder, false)
}

/// Apaga o arquivo `name` de dentro de `dir` se ele ainda é o da varredura (`expected`): uma
/// abertura só, por nome simples; tipo, tamanho, data e atributos são conferidos no próprio
/// identificador, e é por ele que o arquivo é apagado. Nunca uma pasta, nunca através de um
/// link, e um arquivo somente leitura é preservado.
pub fn remove_file_at_checked(dir: &File, name: &OsStr, expected: &FileSnapshot) -> io::Result<()> {
    let (file, info) = open_for_delete(dir, name, FILE_NON_DIRECTORY_FILE)?;
    // O mesmo arquivo da varredura: tamanho, data e, quando a varredura o trouxe, o identificador
    // (um arquivo trocado por outro com o mesmo tamanho e a mesma data também é preservado).
    if info.len != expected.len
        || windows_filetime_to_unix(info.write_time as u64)
            != (expected.mtime_sec, expected.mtime_nsec)
        || (expected.ino != 0 && info.file_id.is_some_and(|id| id != expected.ino))
    {
        return Err(changed_error());
    }
    if info.attributes & FILE_ATTRIBUTE_READONLY != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            t!(
                "O arquivo é somente leitura e foi preservado.",
                "The file is read-only and was preserved."
            ),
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
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                t!("Destino já existe", "Destination already exists"),
            ));
        }
        return Err(err);
    }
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
mod tests {
    use super::*;

    #[test]
    fn filetime_round_trip() {
        let ticks = unix_to_filetime(1_700_000_000, 123_456_700);
        assert_eq!(
            windows_filetime_to_unix(ticks as u64),
            (1_700_000_000, 123_456_700)
        );
        // Uma data anterior a 1970 não vira 1970.
        let old = unix_to_filetime(-150_000_000, 123_456_700);
        assert_eq!(
            windows_filetime_to_unix(old as u64),
            (-150_000_000, 123_456_700)
        );
    }

    #[test]
    fn large_files_are_copied_without_the_cache() {
        let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(base.join("dest")).unwrap();
        let src = base.join("grande.bin");
        // Dois blocos, e o último não fecha um setor.
        let data: Vec<u8> = (0..UNBUFFERED_BLOCK + 5000)
            .map(|i| (i % 251) as u8)
            .collect();
        std::fs::write(&src, &data).unwrap();
        std::fs::write(format!("{}:marca", src.display()), b"veio de fora").unwrap();
        let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());
        let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();
        let src_file = open_source_guarded(&src, &snapshot).unwrap();
        let mut written = 0u64;
        let file = WindowsNativeCopier::new()
            .copy_unbuffered(
                &src_file,
                &snapshot,
                &dest,
                OsStr::new("copia.bin"),
                &CancelToken::default(),
                &mut |n| {
                    written += n;
                    Ok(())
                },
            )
            .unwrap()
            .expect("NTFS aceita a cópia sem cache");
        publish_tmpfile(&file, &dest, OsStr::new("copia.bin")).unwrap();
        drop(file);
        let copy = base.join("dest").join("copia.bin");
        assert_eq!(written, data.len() as u64);
        assert!(std::fs::read(&copy).unwrap() == data, "conteúdo diferente");
        assert_eq!(
            std::fs::read(format!("{}:marca", copy.display())).unwrap(),
            b"veio de fora"
        );
        let modified = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(modified(&copy), modified(&src));
        drop((src_file, dest));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn first_file_stays_armed_streams_are_copied_and_special_files_refused() {
        use windows_sys::Win32::System::IO::DeviceIoControl;
        use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

        let base = std::env::temp_dir().join(format!("gt-copier-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(base.join("dest")).unwrap();
        let stream = |file: &Path| PathBuf::from(format!("{}:marca", file.display()));
        let src = base.join("a.bin");
        std::fs::write(&src, b"conteudo").unwrap();
        std::fs::write(stream(&src), b"veio de fora").unwrap();
        let snapshot = FileSnapshot::from_metadata(&std::fs::symlink_metadata(&src).unwrap());
        let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();
        let cancel = CancelToken::default();
        // Um copiador novo a cada vez: é sempre o primeiro arquivo dele.
        let copy = |name: &str| {
            let mut src_file = open_source_guarded(&src, &snapshot).unwrap();
            WindowsNativeCopier::new()
                .copy_to_tmpfile(
                    &mut src_file,
                    &snapshot,
                    &dest,
                    OsStr::new(name),
                    &cancel,
                    &mut |_| Ok(()),
                )
                .unwrap()
                .expect("arquivo criado dentro da pasta aberta")
        };

        // O programa morre no meio da cópia: o identificador fecha sem a limpeza do `Drop`, e o
        // arquivo some sozinho.
        let killed = copy("morto.bin");
        let handle = unsafe { std::ptr::read(&killed.file) };
        std::mem::forget(killed);
        drop(handle);
        assert_eq!(std::fs::read_dir(base.join("dest")).unwrap().count(), 0);

        // O fluxo alternativo vai junto e a data continua a da origem.
        let done = copy("b.bin");
        publish_tmpfile(&done, &dest, OsStr::new("b.bin")).unwrap();
        drop(done);
        let copied = base.join("dest").join("b.bin");
        assert_eq!(std::fs::read(&copied).unwrap(), b"conteudo");
        assert_eq!(std::fs::read(stream(&copied)).unwrap(), b"veio de fora");
        assert!(
            FileSnapshot::from_metadata(&std::fs::symlink_metadata(&copied).unwrap())
                .matches_content(&snapshot)
        );

        // O arquivo trocado por outro depois da varredura (outro identificador) é recusado.
        let mut other = snapshot;
        other.ino = nt::open_info(&File::open(&copied).unwrap())
            .unwrap()
            .file_id
            .expect("NTFS tem identificador");
        assert!(open_source_guarded(&src, &other).is_err());

        // Um socket (etiqueta 0x80000023, sem dados) não tem conteúdo a copiar.
        let special = base.join("soquete");
        std::fs::write(&special, b"").unwrap();
        let tag: [u32; 2] = [0x8000_0023, 0];
        let file = OpenOptions::new().write(true).open(&special).unwrap();
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_REPARSE_POINT,
                tag.as_ptr() as *const c_void,
                8,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0, "{}", io::Error::last_os_error());
        drop(file);
        let special_snapshot =
            FileSnapshot::from_metadata(&std::fs::symlink_metadata(&special).unwrap());
        let err = open_source_guarded(&special, &special_snapshot).unwrap_err();
        assert!(err.to_string().contains("socket"), "{err}");

        drop(dest);
        std::fs::remove_dir_all(&base).unwrap();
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

        let dir = open_dir_no_symlinks(&base)
            .unwrap()
            .expect("pasta local abre pelo caminho rápido");
        make_dir_at(&dir, OsStr::new("dest")).unwrap();
        assert_eq!(
            make_dir_at(&dir, OsStr::new("dest")).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let dest = open_dir_no_symlinks(&base.join("dest")).unwrap().unwrap();

        let mut copier = WindowsNativeCopier::new();
        let cancel = CancelToken::default();
        let mut written = 0u64;
        let mut copy = |name: &str| {
            let taken = base.join("dest").join(name).exists();
            let mut src_file = open_source_guarded(&src, &snapshot).unwrap();
            let unnamed = copier
                .copy_to_tmpfile(
                    &mut src_file,
                    &snapshot,
                    &dest,
                    OsStr::new(name),
                    &cancel,
                    &mut |n| {
                        written += n;
                        Ok(())
                    },
                )?
                .expect("arquivo criado dentro da pasta aberta");
            // Antes de publicar ninguém abre o arquivo; se não for publicado, ele some. (Com nome
            // temporário, um nome já em uso só é recusado na hora de publicar.)
            assert!(taken || File::open(base.join("dest").join(name)).is_err());
            if name == "abandonado.bin" {
                return Ok(());
            }
            publish_tmpfile(&unnamed, &dest, OsStr::new(name))
        };
        copy("b.bin").unwrap();
        copy("abandonado.bin").unwrap();
        // O nome em uso não é substituído.
        assert_eq!(
            copy("b.bin").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        // Com nome temporário, a terceira cópia grava tudo antes de saber que o nome está em uso.
        let copies = if copier.direct == Some(true) { 2 } else { 3 };
        assert_eq!(written, copies * snapshot.len);
        let copied = base.join("dest").join("b.bin");
        assert_eq!(
            std::fs::read(&copied).unwrap(),
            std::fs::read(&src).unwrap()
        );
        let copied_snapshot =
            FileSnapshot::from_metadata(&std::fs::symlink_metadata(&copied).unwrap());
        assert!(copied_snapshot.matches_content(&snapshot));
        assert_eq!(std::fs::read_dir(base.join("dest")).unwrap().count(), 1);

        let beneath = open_dir_beneath(&base.join("dest"), std::slice::from_ref(&base))
            .unwrap()
            .unwrap();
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
