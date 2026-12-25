//! Pastas e arquivos abertos sem seguir link nem junção, por nome simples dentro da pasta já
//! conferida.
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_SEQUENTIAL_SCAN, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TRAVERSE, GetDriveTypeW, MoveFileExW, SYNCHRONIZE,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE};

use super::SHARE_ALL;
use crate::core::file_snapshot::FileSnapshot;
use crate::platform::windows::fs_ops::{to_wide_long_path, to_wide_null, windows_filetime_to_unix};
use crate::platform::windows::nt;

const DIR_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
/// Etiquetas de itens cujo conteúdo não está no arquivo: atalho de aplicativo da loja, socket e
/// os arquivos especiais do WSL (FIFO e dispositivos). Copiá-los daria um arquivo vazio.
const SPECIAL_TAGS: [u32; 5] = [
    0x8000_001B,
    0x8000_0023,
    0x8000_0024,
    0x8000_0025,
    0x8000_0026,
];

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
pub(super) fn simple_name(name: &OsStr) -> io::Result<Vec<u16>> {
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
    // SAFETY: o texto termina em NUL e vive até o fim da chamada.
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
    // SAFETY: os dois caminhos terminam em NUL.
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
