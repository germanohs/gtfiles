use crate::platform::windows::copier::{on_local_disk, rename_noreplace};
use crate::platform::windows::nt;
use crate::core::file_snapshot::{EntryKind, FileSnapshot, ScanEntry};
use crate::core::paths::normalize_lexical;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{
    FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, GetDiskFreeSpaceExW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, SYNCHRONIZE,
};

pub(crate) fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Converts a path into a NUL-terminated UTF-16 buffer, prepending `\\?\` (or `\\?\UNC\`)
/// when the path length approaches MAX_PATH so long Windows paths work reliably.
pub(crate) fn to_wide_long_path(path: &Path) -> Vec<u16> {
    const SEP: u16 = b'\\' as u16;
    const VERBATIM: [u16; 4] = [SEP, SEP, b'?' as u16, SEP];
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.starts_with(&VERBATIM) || wide.len() < 240 {
        return to_wide_null(path.as_os_str());
    }
    let mut out: Vec<u16> = VERBATIM.to_vec();
    let rest = if wide.starts_with(&[SEP, SEP]) {
        out.extend("UNC\\".encode_utf16());
        &wide[2..]
    } else {
        &wide[..]
    };
    out.extend(rest.iter().map(|&unit| if unit == b'/' as u16 { SEP } else { unit }));
    out.push(0);
    out
}

pub(crate) fn file_id_for_handle(file: &File) -> Option<(u64, u64)> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return None;
    }
    let dev = info.dwVolumeSerialNumber as u64;
    let ino = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
    Some((dev, ino))
}

/// Abre só para consultar (sem pedir leitura), aceita pasta e não segue link nem junção.
fn file_id_for_path(path: &Path) -> Option<(u64, u64)> {
    let f = fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    file_id_for_handle(&f)
}

/// Volume em que o item está: mover dentro do mesmo volume é só renomear.
pub fn volume_id(path: &Path, _meta: &fs::Metadata) -> Option<u64> {
    file_id_for_path(path).map(|(volume, _)| volume)
}

pub(crate) fn windows_filetime_to_unix(ft: u64) -> (i64, i64) {
    // Windows FILETIME epoch is 1601-01-01 in 100ns ticks; Unix epoch is 1970-01-01.
    // Com sinal: uma data anterior a 1970 fica negativa em vez de virar 1970.
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
    let ticks = (ft as i64).saturating_sub(EPOCH_DIFF_100NS);
    (ticks.div_euclid(10_000_000), ticks.rem_euclid(10_000_000) * 100)
}

fn inexact_name_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        t!(
            "Nome terminado em ponto ou espaço: o Windows o confunde com o nome sem esse final. O item foi preservado.",
            "Name ending in a dot or a space: Windows confuses it with the name without that ending. The item was preserved."
        ),
    )
}

fn ends_in_dot_or_space(name: &[u16]) -> bool {
    matches!(name.last(), Some(0x2E | 0x20))
}

/// Recusa um caminho com algum nome terminado em ponto ou espaço. As chamadas comuns do Windows
/// tiram esse final e agem sobre o item vizinho (`a.` vira `a`), enquanto as chamadas por
/// identificador usam o nome exato: misturar as duas apagaria ou copiaria o item errado.
// shortcut: recusa esses nomes; para tratá-los, todo caminho teria de ir ao Windows na forma `\\?\`.
pub fn check_exact_path(path: &Path) -> io::Result<()> {
    for part in path.components() {
        if let std::path::Component::Normal(name) = part
            && ends_in_dot_or_space(&name.encode_wide().collect::<Vec<u16>>())
        {
            return Err(inexact_name_error());
        }
    }
    Ok(())
}

/// Sem identificador de arquivo (`dev` = `ino` = 0): no Windows ele só existe com o arquivo
/// aberto, e abrir cada arquivo da varredura custaria mais que a própria cópia. Quem precisa do
/// identificador usa `file_snapshot_from_open_file` ou `same_path`.
pub fn file_snapshot_from_metadata(_path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    let attrs = meta.file_attributes();
    let (dev, ino) = (0, 0);
    let (mtime_sec, mtime_nsec) = windows_filetime_to_unix(meta.last_write_time());
    let (atime_sec, atime_nsec) = windows_filetime_to_unix(meta.last_access_time());
    FileSnapshot {
        dev,
        ino,
        len: meta.file_size(),
        mtime_sec,
        mtime_nsec,
        atime_sec,
        atime_nsec,
        mode: attrs,
        read_only: (attrs & FILE_ATTRIBUTE_READONLY) != 0,
    }
}

pub fn file_snapshot_from_open_file(file: &File, meta: &fs::Metadata) -> FileSnapshot {
    let attrs = meta.file_attributes();
    let (dev, ino) = file_id_for_handle(file).unwrap_or((0, 0));
    let (mtime_sec, mtime_nsec) = windows_filetime_to_unix(meta.last_write_time());
    let (atime_sec, atime_nsec) = windows_filetime_to_unix(meta.last_access_time());
    FileSnapshot {
        dev,
        ino,
        len: meta.file_size(),
        mtime_sec,
        mtime_nsec,
        atime_sec,
        atime_nsec,
        mode: attrs,
        read_only: (attrs & FILE_ATTRIBUTE_READONLY) != 0,
    }
}

pub fn same_path(left: &Path, right: &Path) -> bool {
    let l = normalize_lexical(left);
    let r = normalize_lexical(right);
    if l.to_string_lossy()
        .eq_ignore_ascii_case(&r.to_string_lossy())
    {
        return true;
    }
    // O destino primeiro: numa cópia ele quase nunca existe, e aí a origem nem é aberta.
    if let Some((rd, ri)) = file_id_for_path(&r)
        && let Some((ld, li)) = file_id_for_path(&l)
    {
        return ld == rd && li == ri && (ld != 0 || li != 0);
    }
    false
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    let _src_meta = fs::symlink_metadata(source)?;
    if fs::symlink_metadata(target).is_ok() {
        let same_case_only = source
            .to_string_lossy()
            .eq_ignore_ascii_case(&target.to_string_lossy())
            || same_path(source, target);
        if same_case_only {
            let parent = source.parent().unwrap_or_else(|| Path::new("C:\\"));
            let temp = parent.join(format!(".gt-rename-{}", Uuid::new_v4().simple()));
            fs::rename(source, &temp)?;
            if let Err(err) = fs::rename(&temp, target) {
                let _ = fs::rename(&temp, source);
                return Err(err);
            }
            return Ok(());
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("Já existe um item com esse nome.", "An item with that name already exists."),
        ));
    }
    rename_noreplace(source, target)
}

/// Troca o destino pelo temporário em uma operação só, como o `rename` do Linux.
pub fn atomic_replace(tmp_path: &Path, target_path: &Path) -> io::Result<()> {
    fs::rename(tmp_path, target_path)
}

/// O mesmo teste de `is_hidden_entry` para um item de listagem: no Windows a listagem já traz
/// os atributos, então não custa outra consulta.
pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    is_hidden_entry(&entry.file_name().to_string_lossy(), entry.metadata().ok().as_ref())
}

pub fn is_hidden_entry(name: &str, meta: Option<&fs::Metadata>) -> bool {
    if let Some(m) = meta
        && (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0
    {
        return true;
    }
    name.starts_with('.')
}

/// Link simbólico ou junção (pontos de nova análise que levam a outro lugar). Os outros pontos de
/// nova análise, como os arquivos na nuvem do OneDrive, são arquivos e pastas comuns para o app.
pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Dá para gravar na pasta `dir`?
pub fn dir_is_writable(dir: &Path) -> bool {
    !fs::metadata(dir).map(|m| m.permissions().readonly()).unwrap_or(true)
}

/// `source` e `target` estão no mesmo sistema de arquivos? Vale a unidade (a letra ou o
/// compartilhamento) do começo do caminho.
pub fn same_filesystem(source: &Path, target: &Path) -> bool {
    source.components().next() == target.components().next()
}

/// Os atributos do Windows por extenso ("Somente leitura, Oculto"); "Normal" se nenhum.
fn attribute_names(attributes: u32) -> String {
    let names: Vec<&str> = [
        (0x1, t!("Somente leitura", "Read-only")),
        (0x2, t!("Oculto", "Hidden")),
        (0x4, t!("Sistema", "System")),
        (0x20, t!("Arquivo", "Archive")),
        (0x200, t!("Esparso", "Sparse")),
        (0x800, t!("Compactado", "Compressed")),
        (0x1000, t!("Fora de linha", "Offline")),
        (0x4000, t!("Criptografado", "Encrypted")),
    ]
    .into_iter()
    .filter(|(bit, _)| attributes & bit != 0)
    .map(|(_, name)| name)
    .collect();
    if names.is_empty() { "Normal".to_string() } else { names.join(", ") }
}

/// Linhas da janela de propriedades próprias deste sistema: os atributos do arquivo.
pub fn extra_properties(meta: &fs::Metadata, _is_directory: bool) -> Vec<(String, String)> {
    vec![(t!("Atributos", "Attributes").to_string(), attribute_names(meta.file_attributes()))]
}

pub fn file_mode(meta: &fs::Metadata) -> u32 {
    meta.file_attributes()
}

pub fn set_owner_rw_permissions(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

/// No Windows a pesquisa não mapeia arquivos: um arquivo mapeado não pode ser salvo nem apagado
/// por outro programa enquanto a busca passa, e uma unidade de rede que cai derruba o processo.
/// O tipo existe para o código comum compilar; `map` nunca devolve um.
pub struct MappedFile(std::convert::Infallible);

impl MappedFile {
    pub fn map(_file: &File, _len: u64) -> Option<Self> {
        None
    }

    pub fn bytes(&self) -> &[u8] {
        match self.0 {}
    }

    pub fn faulted(&self) -> bool {
        match self.0 {}
    }
}

pub fn hint_sequential_read(_file: &File) {}

/// A ordem e o número de threads do motor mudam em btrfs, que só existe no Linux.
pub fn is_btrfs(_path: &Path) -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub free: u64,
    pub available: u64,
}

impl DiskSpace {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    let wide = to_wide_long_path(path);
    let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(DiskSpace { total, free, available })
}

/// Retrato de um item selecionado pelo usuário, com o identificador do arquivo (uma abertura a
/// mais, que só vale a pena para os poucos itens da seleção; a varredura usa `scan_dir`).
pub fn file_snapshot_with_id(path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    let mut snapshot = file_snapshot_from_metadata(path, meta);
    if on_local_disk(path)
        && let Some((_, id)) = file_id_for_path(path)
        && nt::known_file_id(id)
    {
        snapshot.ino = id;
    }
    snapshot
}

/// Lista `dir` para a varredura. O Windows entrega nome, tamanho, datas, atributos e o
/// identificador de cada arquivo na própria listagem, 64 KiB de itens por chamada: a varredura não
/// abre nenhum arquivo e ainda assim sabe reconhecer, na hora de apagar, um arquivo que foi
/// trocado por outro. `each` devolve `false` para parar.
pub fn scan_dir(dir: &Path, each: &mut dyn FnMut(io::Result<ScanEntry>) -> bool) -> io::Result<()> {
    const BLOCK_BYTES: usize = 64 * 1024;
    const ERROR_NO_MORE_FILES: i32 = 18;
    /// Links e junções têm este bit na etiqueta; os outros pontos de nova análise são itens comuns.
    const NAME_SURROGATE_BIT: u32 = 0x2000_0000;
    /// Onde o nome começa dentro de cada registro da listagem.
    const NAME_OFFSET: usize = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    // Aberta como o `read_dir` do `std` abre (pastas na nuvem continuam sendo preenchidas pelo
    // provedor ao listar). Uma pasta trocada por junção depois da conferência é barrada adiante:
    // a pasta de destino e, em disco local, a exclusão são abertas recusando link em qualquer
    // componente, e cada arquivo de origem é conferido pelo identificador que esta listagem traz.
    // Em caminho de rede a exclusão é pelo caminho, conferida por tamanho e data.
    let handle = fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?;
    let with_ids = on_local_disk(dir);
    // `u64` para o bloco nascer alinhado como os registros pedem.
    let mut block = vec![0u64; BLOCK_BYTES / 8];
    let mut class = FileIdBothDirectoryRestartInfo;
    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(handle.as_raw_handle(), class, block.as_mut_ptr() as *mut c_void, BLOCK_BYTES as u32)
        };
        if ok == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
                return Ok(());
            }
            // Sistema de arquivos que não entrega a listagem com identificador (alguns de rede):
            // vale a listagem comum. Só na primeira chamada, antes de qualquer item ser entregue.
            return if class == FileIdBothDirectoryRestartInfo { scan_dir_plain(dir, each) } else { Err(err) };
        }
        class = FileIdBothDirectoryInfo;
        let mut offset = 0usize;
        loop {
            // Um driver de sistema de arquivos com defeito não pode levar a leitura para fora do bloco.
            let bad_listing = || io::Error::new(io::ErrorKind::InvalidData, "FILE_ID_BOTH_DIR_INFO");
            if !offset.is_multiple_of(8) || offset + size_of::<FILE_ID_BOTH_DIR_INFO>() > BLOCK_BYTES {
                return Err(bad_listing());
            }
            // SAFETY: o registro inteiro está dentro do bloco e alinhado em 8 bytes (conferido
            // acima); o nome, que vem logo após o registro, é conferido antes de ser lido.
            let (next, entry) = unsafe {
                let record = (block.as_ptr() as *const u8).add(offset) as *const FILE_ID_BOTH_DIR_INFO;
                let info = &*record;
                if offset + NAME_OFFSET + info.FileNameLength as usize > BLOCK_BYTES {
                    return Err(bad_listing());
                }
                let name = std::slice::from_raw_parts(
                    std::ptr::addr_of!((*record).FileName) as *const u16,
                    info.FileNameLength as usize / 2,
                );
                let dot = b'.' as u16;
                let entry = (name != [dot] && name != [dot, dot]).then(|| {
                    let attrs = info.FileAttributes;
                    // Em um ponto de nova análise, `EaSize` traz a etiqueta dele.
                    let kind = if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 && info.EaSize & NAME_SURROGATE_BIT != 0 {
                        EntryKind::Link
                    } else if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                        EntryKind::Directory
                    } else {
                        EntryKind::File
                    };
                    let (mtime_sec, mtime_nsec) = windows_filetime_to_unix(info.LastWriteTime as u64);
                    let (atime_sec, atime_nsec) = windows_filetime_to_unix(info.LastAccessTime as u64);
                    let id = info.FileId as u64;
                    let snapshot = FileSnapshot {
                        dev: 0,
                        // 0 = sem identificador: as conferências ficam com tamanho e data.
                        ino: if with_ids && nt::known_file_id(id) { id } else { 0 },
                        len: info.EndOfFile as u64,
                        mtime_sec,
                        mtime_nsec,
                        atime_sec,
                        atime_nsec,
                        mode: attrs,
                        read_only: attrs & FILE_ATTRIBUTE_READONLY != 0,
                    };
                    let info = if ends_in_dot_or_space(name) { Err(inexact_name_error()) } else { Ok((kind, snapshot)) };
                    ScanEntry { name: OsString::from_wide(name), info }
                });
                (info.NextEntryOffset as usize, entry)
            };
            if let Some(entry) = entry
                && !each(Ok(entry))
            {
                return Ok(());
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
    }
}

/// A listagem comum, sem identificador de arquivo.
fn scan_dir_plain(dir: &Path, each: &mut dyn FnMut(io::Result<ScanEntry>) -> bool) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry.map(|e| ScanEntry {
            name: e.file_name(),
            info: check_exact_path(Path::new(&e.file_name())).and_then(|_| e.metadata()).map(|meta| {
                let kind = if is_link_or_reparse(&meta) {
                    EntryKind::Link
                } else if meta.is_dir() {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                (kind, file_snapshot_from_metadata(dir, &meta))
            }),
        });
        if !each(entry) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_operations::FileOperationService;
    use crate::core::operation_progress::CancelToken;
    use std::path::PathBuf;

    #[test]
    fn attributes_are_spelled_out() {
        assert_eq!(attribute_names(0x80), "Normal");
        assert_eq!(attribute_names(0x1 | 0x2 | 0x10), "Somente leitura, Oculto");
    }

    /// Vizinhos `a` e `a.`: as chamadas comuns do Windows tratariam `a.` como `a`.
    #[test]
    fn names_ending_in_dot_or_space_are_refused() {
        assert!(check_exact_path(Path::new(r"C:\x\a.b\c")).is_ok());
        for bad in [r"C:\x\a.", r"C:\x\a \c", r"C:\x\a..\c"] {
            assert!(check_exact_path(Path::new(bad)).is_err(), "{bad}");
        }

        let base = std::env::temp_dir().join(format!("gt-exato-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(base.join("a")).unwrap();
        fs::write(base.join("a").join("fica.txt"), b"x").unwrap();
        // A forma `\\?\` cria o nome exato.
        let exact = PathBuf::from(format!(r"\\?\{}\a.", base.canonicalize().unwrap().display().to_string().trim_start_matches(r"\\?\")));
        fs::create_dir(&exact).unwrap();

        let mut refused = 0;
        scan_dir(&base, &mut |entry| {
            let entry = entry.unwrap();
            assert_eq!(entry.info.is_err(), entry.name == "a.");
            refused += entry.info.is_err() as usize;
            true
        })
        .unwrap();
        assert_eq!(refused, 1);

        // Apagar `a.` pelo motor não toca em `a`.
        let res = FileOperationService::delete(&[base.join("a.")], 1, 1, CancelToken::new(), 1, None::<fn(_)>);
        assert!(!res.errors.is_empty());
        assert!(base.join("a").join("fica.txt").exists());

        fs::remove_dir(&exact).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }
}
