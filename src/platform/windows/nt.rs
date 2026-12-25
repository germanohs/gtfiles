//! Chamadas nativas do NT feitas a partir de um identificador já aberto: abrir, criar, renomear
//! e apagar por nome simples dentro de uma pasta aberta, sem o Windows percorrer o caminho inteiro
//! de novo a cada arquivo. É o equivalente de `openat`/`linkat`/`unlinkat` do Linux.
use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::{null, null_mut};
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_INFORMATION_CLASS, FILE_INTERNAL_INFORMATION, FILE_NETWORK_OPEN_INFORMATION,
    FILE_RENAME_INFORMATION, FILE_STAT_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    FileInternalInformation, FileNetworkOpenInformation, FileRenameInformation,
    FileStatInformation, NtCreateFile, NtQueryInformationFile, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    NTSTATUS, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, RtlNtStatusToDosError, UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_ON_CLOSE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO,
    FILE_DISPOSITION_INFO_EX, FileAttributeTagInfo, FileBasicInfo, FileDispositionInfo,
    FileDispositionInfoEx, GetFileInformationByHandleEx, SYNCHRONIZE, SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

/// O Windows achou um link ou junção no caminho e a abertura pedia para não seguir nenhum.
pub(crate) const ERROR_REPARSE_POINT_ENCOUNTERED: i32 = 4395;

/// Links e junções têm este bit na etiqueta ("name surrogate"): levam a outro lugar. Os outros
/// pontos de nova análise (arquivos na nuvem, deduplicação) são arquivos e pastas comuns.
const NAME_SURROGATE_BIT: u32 = 0x2000_0000;

pub(crate) fn wide(name: &OsStr) -> Vec<u16> {
    name.encode_wide().collect()
}

fn status_error(status: NTSTATUS) -> io::Error {
    // SAFETY: a chamada só traduz um número.
    io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32)
}

/// Como abrir ou criar dentro de uma pasta aberta.
pub(crate) struct Open {
    pub access: u32,
    pub share: u32,
    /// `FILE_OPEN` (precisa existir) ou `FILE_CREATE` (não pode existir).
    pub disposition: u32,
    pub options: u32,
    /// Recusa link ou junção em qualquer componente de `name`.
    pub dont_reparse: bool,
    /// Tamanho final, para o sistema reservar o espaço na própria criação.
    pub allocation: Option<i64>,
}

/// Abre ou cria `name` dentro de `root`. `name` é um nome simples ou um caminho relativo com `\`,
/// sem o limite de 260 caracteres. O identificador devolvido é síncrono, como os do `std`.
pub(crate) fn open_relative(root: &File, name: &[u16], open: &Open) -> io::Result<File> {
    let bytes = name.len() * 2;
    if bytes == 0 || bytes > u16::MAX as usize - 1 {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let unicode = UNICODE_STRING {
        Length: bytes as u16,
        MaximumLength: bytes as u16,
        Buffer: name.as_ptr() as *mut u16,
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: root.as_raw_handle(),
        ObjectName: &unicode,
        Attributes: OBJ_CASE_INSENSITIVE
            | if open.dont_reparse {
                OBJ_DONT_REPARSE
            } else {
                0
            },
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = null_mut();
    let mut iosb = IO_STATUS_BLOCK::default();
    // SAFETY: tudo o que os ponteiros alcançam (nome, pasta aberta, tamanho) vive até o fim da chamada.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            open.access | SYNCHRONIZE,
            &attributes,
            &mut iosb,
            open.allocation
                .as_ref()
                .map_or(null(), |size| size as *const i64),
            FILE_ATTRIBUTE_NORMAL,
            open.share,
            open.disposition,
            open.options | FILE_SYNCHRONOUS_IO_NONALERT,
            null(),
            0,
        )
    };
    if status < 0 {
        return Err(status_error(status));
    }
    // SAFETY: o identificador acabou de ser aberto e passa a pertencer ao File.
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// Dá ao arquivo aberto o nome `leaf` na mesma pasta em que ele está, sem substituir nada
/// (`AlreadyExists` se o nome estiver em uso). Atômico, e não percorre nenhum caminho de novo.
/// O identificador precisa ter sido aberto com acesso `DELETE`.
pub(crate) fn rename_in_place(file: &File, leaf: &[u16]) -> io::Result<()> {
    let bytes = leaf.len() * 2;
    let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let length = (offset + bytes).max(size_of::<FILE_RENAME_INFORMATION>());
    // `u64` para o bloco nascer alinhado como a estrutura pede.
    let mut block = vec![0u64; length.div_ceil(8)];
    let info = block.as_mut_ptr() as *mut FILE_RENAME_INFORMATION;
    let mut iosb = IO_STATUS_BLOCK::default();
    // SAFETY: `block` é alinhado e tem lugar para a estrutura e o nome; a chamada só o lê.
    let status = unsafe {
        (*info).Anonymous.Flags = 0; // não substitui
        (*info).RootDirectory = null_mut(); // nome simples: fica na mesma pasta
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            leaf.as_ptr() as *const u8,
            (info as *mut u8).add(offset),
            bytes,
        );
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut iosb,
            info as *const c_void,
            length as u32,
            FileRenameInformation,
        )
    };
    if status < 0 {
        return Err(status_error(status));
    }
    Ok(())
}

/// Apaga o arquivo pelo próprio identificador (aberto com acesso `DELETE`): o nome some na hora,
/// mesmo com o arquivo aberto em outro programa. Sem `ignore_read_only`, um arquivo somente
/// leitura é recusado pelo próprio sistema.
pub(crate) fn delete_by_handle(file: &File, ignore_read_only: bool) -> io::Result<()> {
    let handle = file.as_raw_handle();
    let mut flags = FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS;
    if ignore_read_only {
        flags |= FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE;
    }
    let info = FILE_DISPOSITION_INFO_EX { Flags: flags };
    let size = size_of::<FILE_DISPOSITION_INFO_EX>() as u32;
    // SAFETY: `info` é a estrutura que esta classe espera e `size` é o tamanho dela.
    if unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfoEx,
            &info as *const _ as *const c_void,
            size,
        )
    } != 0
    {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    // FAT, exFAT e servidores de rede antigos não conhecem a forma nova: vale a clássica.
    // (87 = parâmetro inválido, 50 = não suportado, 1 = função inválida; os mesmos do `std`.)
    if !matches!(err.raw_os_error(), Some(87 | 50 | 1)) {
        return Err(err);
    }
    if ignore_read_only {
        let _ = set_basic_info(file, 0, 0, FILE_ATTRIBUTE_NORMAL);
    }
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    let size = size_of::<FILE_DISPOSITION_INFO>() as u32;
    // SAFETY: `info` é a estrutura que esta classe espera e `size` é o tamanho dela.
    if unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfo,
            &info as *const _ as *const c_void,
            size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Arma (`on`) ou desarma o "apagar ao fechar" do identificador. Armado, o arquivo some sozinho
/// quando o identificador fecha, mesmo que o programa seja encerrado à força. Só muda um estado
/// em memória: não custa uma gravação no disco. FAT e exFAT não conhecem o pedido (erro).
pub(crate) fn set_delete_on_close(file: &File, on: bool) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_ON_CLOSE | if on { FILE_DISPOSITION_FLAG_DELETE } else { 0 },
    };
    let size = size_of::<FILE_DISPOSITION_INFO_EX>() as u32;
    // SAFETY: `info` é a estrutura que esta classe espera e `size` é o tamanho dela.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfoEx,
            &info as *const _ as *const c_void,
            size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Datas (em unidades de 100 ns desde 1601; 0 = não mexe) e atributos em uma chamada só.
pub(crate) fn set_basic_info(
    file: &File,
    access_time: i64,
    write_time: i64,
    attributes: u32,
) -> io::Result<()> {
    let info = FILE_BASIC_INFO {
        CreationTime: 0,
        LastAccessTime: access_time,
        LastWriteTime: write_time,
        ChangeTime: 0,
        FileAttributes: attributes,
    };
    let size = size_of::<FILE_BASIC_INFO>() as u32;
    // SAFETY: `info` é a estrutura que esta classe espera e `size` é o tamanho dela.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileBasicInfo,
            &info as *const _ as *const c_void,
            size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Tamanho, data de modificação (100 ns desde 1601), atributos, etiqueta do ponto de nova
/// análise (0 se não for um) e identificador do arquivo aberto.
pub(crate) struct OpenInfo {
    pub len: u64,
    pub write_time: i64,
    pub attributes: u32,
    pub reparse_tag: u32,
    /// O mesmo número que a listagem da pasta traz. `None` onde não há um: aí a conferência fica
    /// só com tamanho e data, em vez de recusar um arquivo que não mudou.
    pub file_id: Option<u64>,
}

impl OpenInfo {
    /// Link simbólico ou junção?
    pub fn is_link(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            && self.reparse_tag & NAME_SURROGATE_BIT != 0
    }
}

/// Uma consulta ao identificador aberto que devolve uma estrutura de tamanho fixo.
fn query<T: Copy>(file: &File, class: FILE_INFORMATION_CLASS) -> io::Result<T> {
    // SAFETY: `T` é sempre uma estrutura simples do sistema, válida com todos os bytes em zero.
    let mut info: T = unsafe { std::mem::zeroed() };
    let mut iosb = IO_STATUS_BLOCK::default();
    // SAFETY: o sistema grava no máximo `size_of::<T>()` bytes em `info`.
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut iosb,
            &mut info as *mut T as *mut c_void,
            size_of::<T>() as u32,
            class,
        )
    };
    if status < 0 {
        return Err(status_error(status));
    }
    Ok(info)
}

/// 0 e -1 são os valores que os sistemas de arquivos usam para "sem identificador" (FAT; ReFS
/// quando o identificador não cabe em 64 bits).
pub(crate) fn known_file_id(id: u64) -> bool {
    id != 0 && id != u64::MAX
}

/// Tudo em uma chamada só onde o sistema de arquivos sabe responder assim (NTFS e ReFS, Windows 10
/// 1709 em diante); senão, as consultas clássicas, uma para cada parte.
pub(crate) fn open_info(file: &File) -> io::Result<OpenInfo> {
    if let Ok(stat) = query::<FILE_STAT_INFORMATION>(file, FileStatInformation) {
        return Ok(OpenInfo {
            len: stat.EndOfFile as u64,
            write_time: stat.LastWriteTime,
            attributes: stat.FileAttributes,
            reparse_tag: stat.ReparseTag,
            file_id: Some(stat.FileId as u64).filter(|&id| known_file_id(id)),
        });
    }
    let info = query::<FILE_NETWORK_OPEN_INFORMATION>(file, FileNetworkOpenInformation)?;
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        let size = size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32;
        // SAFETY: `tag` é a estrutura que esta classe espera e `size` é o tamanho dela.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileAttributeTagInfo,
                &mut tag as *mut _ as *mut c_void,
                size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(OpenInfo {
        len: info.EndOfFile as u64,
        write_time: info.LastWriteTime,
        attributes: info.FileAttributes,
        reparse_tag: tag.ReparseTag,
        file_id: query::<FILE_INTERNAL_INFORMATION>(file, FileInternalInformation)
            .ok()
            .map(|id| id.IndexNumber as u64)
            .filter(|&id| known_file_id(id)),
    })
}
