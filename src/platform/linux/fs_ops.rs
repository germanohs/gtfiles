use crate::platform::linux::copier::rename_noreplace;
use crate::core::file_snapshot::{EntryKind, FileSnapshot, ScanEntry};
use crate::core::models::format_size;
use crate::core::paths::normalize_lexical;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use uuid::Uuid;

pub fn file_snapshot_from_metadata(_path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    let mode = meta.mode();
    FileSnapshot {
        dev: meta.dev(),
        ino: meta.ino(),
        len: meta.len(),
        mtime_sec: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        atime_sec: meta.atime(),
        atime_nsec: meta.atime_nsec(),
        mode,
        read_only: (mode & 0o200) == 0,
    }
}

/// Dá para gravar na pasta `dir`?
pub fn dir_is_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// `source` e `target` estão no mesmo sistema de arquivos? Na dúvida, sim.
pub fn same_filesystem(source: &Path, target: &Path) -> bool {
    match (fs::symlink_metadata(source), fs::metadata(target)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => true,
    }
}

/// Permissões no formato do `ls -l` (`drwxr-xr-x`).
fn mode_string(mode: u32, dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if dir { 'd' } else { '-' });
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Linhas da janela de propriedades próprias deste sistema: permissões, dono, tamanho em disco
/// e inode.
pub fn extra_properties(meta: &fs::Metadata, is_directory: bool) -> Vec<(String, String)> {
    let mode = meta.mode();
    let mut rows = vec![
        (t!("Permissões", "Permissions").to_string(), format!("{}  ({:o})", mode_string(mode, is_directory), mode & 0o7777)),
        (t!("Dono (uid:gid)", "Owner (uid:gid)").to_string(), format!("{}:{}", meta.uid(), meta.gid())),
    ];
    if !is_directory {
        rows.push((t!("Em disco", "Size on disk").to_string(), format_size(meta.blocks() * 512)));
    }
    rows.push(("Inode".to_string(), tf!("{} · dispositivo {}", "{} · device {}", meta.ino(), meta.dev())));
    rows
}

/// `true` em btrfs: lá cada criação/remoção é uma transação na árvore de metadados e a
/// localidade (arquivos da mesma pasta juntos, poucas threads na exclusão) é o que rende.
/// Em ext4/XFS/F2FS o gargalo é a trava por pasta → intercalar pastas e usar muitas threads.
pub fn is_btrfs(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statfs(c.as_ptr(), &mut st) == 0 && st.f_type as i64 == 0x9123_683E }
}

/// Volume em que o item está: mover dentro do mesmo volume é só renomear.
pub fn volume_id(_path: &Path, meta: &fs::Metadata) -> Option<u64> {
    Some(meta.dev())
}

pub fn same_path(left: &Path, right: &Path) -> bool {
    let l = normalize_lexical(left);
    let r = normalize_lexical(right);
    if l == r {
        return true;
    }
    // O destino primeiro: numa cópia ele quase nunca existe, e aí a origem nem é consultada.
    if let Ok(rm) = fs::symlink_metadata(&r)
        && let Ok(lm) = fs::symlink_metadata(&l)
    {
        return lm.dev() == rm.dev() && lm.ino() == rm.ino();
    }
    false
}

pub fn safe_rename(source: &Path, target: &Path) -> io::Result<()> {
    if source == target {
        return Ok(());
    }
    let src_meta = fs::symlink_metadata(source)?;
    if let Ok(tgt_meta) = fs::symlink_metadata(target) {
        if src_meta.dev() == tgt_meta.dev() && src_meta.ino() == tgt_meta.ino() {
            let parent = source.parent().unwrap_or_else(|| Path::new("/"));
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

pub fn atomic_replace(tmp_path: &Path, target_path: &Path) -> io::Result<()> {
    fs::rename(tmp_path, target_path)
}

/// O mesmo teste de `is_hidden_entry` para um item de listagem, sem consultar o arquivo.
pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().first() == Some(&b'.')
}

pub fn is_hidden_entry(name: &str, _meta: Option<&fs::Metadata>) -> bool {
    name.starts_with('.')
}

pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

pub fn file_mode(meta: &fs::Metadata) -> u32 {
    meta.permissions().mode()
}

pub fn set_owner_rw_permissions(path: &Path) {
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

pub fn hint_sequential_read(file: &File) {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = file;
}

/// Espaço da partição que contém `path` (`statvfs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Capacidade do sistema de arquivos.
    pub total: u64,
    /// Livre no total (inclui a reserva do root).
    pub free: u64,
    /// Livre para usuários comuns.
    pub available: u64,
}

impl DiskSpace {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

pub fn disk_space(path: &Path) -> io::Result<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` é uma string C válida e `st` é um buffer do tamanho certo.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let frsize = if st.f_frsize > 0 { st.f_frsize as u64 } else { st.f_bsize as u64 };
    Ok(DiskSpace {
        total: st.f_blocks as u64 * frsize,
        free: st.f_bfree as u64 * frsize,
        available: st.f_bavail as u64 * frsize,
    })
}

/// No Linux todo nome é exato: nada a recusar (no Windows, nomes terminados em ponto ou espaço).
pub fn check_exact_path(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Retrato de um item selecionado pelo usuário, com o identificador do arquivo.
pub fn file_snapshot_with_id(path: &Path, meta: &fs::Metadata) -> FileSnapshot {
    file_snapshot_from_metadata(path, meta)
}

/// Lista `dir` para a varredura: nome, tipo e retrato de cada item (`statx` relativo ao descritor
/// da pasta, sem resolver o caminho de novo). `each` devolve `false` para parar; um erro ao ler a
/// própria pasta no meio da listagem chega a `each` como `Err`.
pub fn scan_dir(dir: &Path, each: &mut dyn FnMut(io::Result<ScanEntry>) -> bool) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry.map(|e| ScanEntry {
            name: e.file_name(),
            info: e.metadata().map(|meta| {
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
            }),
        });
        if !each(entry) {
            break;
        }
    }
    Ok(())
}
