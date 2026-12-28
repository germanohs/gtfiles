//! Consultas ao sistema de arquivos do Linux.
use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::path::Path;

pub use crate::platform::files::safe_rename;
pub use crate::platform::unix_fs_ops::*;

/// `true` em btrfs: lá cada criação/remoção é uma transação na árvore de metadados e a
/// localidade (arquivos da mesma pasta juntos, poucas threads na exclusão) é o que rende.
/// Em ext4/XFS/F2FS o gargalo é a trava por pasta → intercalar pastas e usar muitas threads.
pub fn is_btrfs(path: &Path) -> bool {
    fs_type(path) == Some(libc::BTRFS_SUPER_MAGIC as u32)
}

/// Só ajustamos a fila ao número de CPUs em sistemas de arquivos locais conhecidos.
pub(crate) fn is_local_fs(path: &Path) -> bool {
    fs_type(path).is_some_and(|kind| kind == libc::TMPFS_MAGIC as u32 || disk_fs(kind))
}

/// A leitura antecipada só interessa quando é preciso transportar os dados.
/// Subvolumes do mesmo Btrfs podem ter st_dev diferentes e aceitar reflink.
pub(crate) fn between_local_volumes(src: &Path, dev: u64, dest: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Some(from), Some(to)) = (fs_type(src), fs_type(dest)) else {
        return false;
    };
    disk_fs(from)
        && disk_fs(to)
        && !(from == to && from == libc::BTRFS_SUPER_MAGIC as u32)
        && fs::metadata(dest).is_ok_and(|m| m.dev() != dev)
}

/// Indício de leitura em disco desde a criação deste executor.
pub(crate) fn thread_read_from_disk() -> bool {
    thread_input_blocks().is_some_and(|n| n > 0)
}

/// Contador acumulado. Um executor pode processar mais de um arquivo.
pub(super) fn thread_input_blocks() -> Option<libc::c_long> {
    let mut usage = std::mem::MaybeUninit::uninit();
    // SAFETY: getrusage inicializa o registro no sucesso. A falha só dispensa a dica.
    unsafe {
        (libc::getrusage(libc::RUSAGE_THREAD, usage.as_mut_ptr()) == 0)
            .then(|| usage.assume_init().ru_inblock)
    }
}

pub(crate) fn hint_read_soon(file: &File, len: u64) {
    // SAFETY: descritor aberto e comprimento limitado pelo lote de pequenos arquivos.
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, len as _, libc::POSIX_FADV_WILLNEED);
    }
}

/// Confere o arquivo já aberto. Uma subpasta pode estar em outra montagem.
fn file_fs_type(file: &File) -> Option<u32> {
    // SAFETY: `statfs` só tem inteiros, e zero é um valor válido.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: o arquivo está aberto e `st` é um buffer do tamanho certo.
    (unsafe { libc::fstatfs(file.as_raw_fd(), &mut st) } == 0).then_some(st.f_type as u32)
}

/// Usuário com as permissões que valem para este processo.
pub(crate) fn effective_uid() -> u32 {
    // SAFETY: a chamada não recebe nada e nunca falha.
    unsafe { libc::geteuid() }
}

pub(super) fn is_local_disk(file: &File) -> bool {
    file_fs_type(file).is_some_and(disk_fs)
}

pub(super) fn is_btrfs_file(file: &File) -> bool {
    file_fs_type(file) == Some(libc::BTRFS_SUPER_MAGIC as u32)
}

fn disk_fs(kind: u32) -> bool {
    [
        libc::BTRFS_SUPER_MAGIC,
        libc::EXT4_SUPER_MAGIC,
        libc::F2FS_SUPER_MAGIC,
        libc::XFS_SUPER_MAGIC,
    ]
    .iter()
    .any(|&local| local as u32 == kind)
}

fn fs_type(path: &Path) -> Option<u32> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statfs` só tem inteiros, e zero é um valor válido.
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` é uma string C válida e `st` é um buffer do tamanho certo.
    (unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0).then_some(st.f_type as u32)
}

/// O mesmo teste de `is_hidden_entry` para um item de listagem, sem consultar o arquivo.
pub fn is_hidden_dir_entry(entry: &fs::DirEntry) -> bool {
    entry.file_name().as_encoded_bytes().first() == Some(&b'.')
}

pub fn is_hidden_entry(name: &str, _meta: Option<&fs::Metadata>) -> bool {
    name.starts_with('.')
}

pub fn hint_sequential_read(file: &File) {
    // SAFETY: o arquivo está aberto, e isto é só uma dica ao cache.
    unsafe {
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_SEQUENTIAL);
    }
}

/// Grava no disco o que ainda está no cache do sistema de arquivos de `dir` (`syncfs`).
pub fn flush_filesystem(dir: &Path) -> std::io::Result<()> {
    let dir = File::open(dir)?;
    // SAFETY: descritor aberto durante a chamada.
    if unsafe { libc::syncfs(dir.as_raw_fd()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// O_PATH permite mudar o modo até de arquivos sem permissão de leitura.
/// O descritor mantém o objeto original se alguém trocar o nome por um link.
pub(crate) fn permission_handle(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)
}

pub(crate) fn handle_path(file: &File) -> std::path::PathBuf {
    format!("/proc/self/fd/{}", file.as_raw_fd()).into()
}

/// Só chamar depois de conferir o tipo e a identidade do objeto aberto.
pub(crate) fn set_handle_mode(file: &File, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: o descritor permanece aberto e o caminho vazio termina em NUL.
    let result = unsafe {
        libc::syscall(
            libc::SYS_fchmodat2,
            file.as_raw_fd(),
            c"".as_ptr(),
            mode as libc::mode_t,
            libc::AT_EMPTY_PATH,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if !matches!(
        error.raw_os_error(),
        Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP)
    ) {
        return Err(error);
    }
    // Kernels sem fchmodat2/AT_EMPTY_PATH. Nunca reabrir o caminho da seleção.
    fs::set_permissions(handle_path(file), fs::Permissions::from_mode(mode))
}
