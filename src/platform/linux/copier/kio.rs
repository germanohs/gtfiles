//! Alguns destinos KIO-FUSE não oferecem todos os metadados POSIX.
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::platform::linux::storage_parsers::unescape_mount_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Ftp,
    Smb,
    WebDav,
}

fn scheme(name: &OsStr) -> Option<Protocol> {
    match name.to_str()? {
        "ftp" => Some(Protocol::Ftp),
        "smb" => Some(Protocol::Smb),
        "webdav" | "webdavs" => Some(Protocol::WebDav),
        _ => None,
    }
}

/// Considera só o protocolo imediatamente abaixo da montagem do descritor.
/// Isso evita confundir uma pasta chamada ftp ou uma submontagem com o KIO.
fn protocol(path: &Path, id: &str, mounts: &str) -> Option<Protocol> {
    let line = mounts
        .lines()
        .find(|line| line.split_ascii_whitespace().next() == Some(id))?;
    let (fields, _) = line.split_once(" - fuse.kio-fuse ")?;
    let root = unescape_mount_path(fields.split_ascii_whitespace().nth(4)?);
    let relative = path.strip_prefix(root).ok()?;
    scheme(relative.iter().next()?)
}

fn detect(file: &File, path: &Path) -> Option<Protocol> {
    // O caminho local comum não consulta o procfs.
    if !path.iter().any(|c| scheme(c).is_some()) {
        return None;
    }
    let fd = file.as_raw_fd();
    let info = fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok()?;
    let id = info.lines().find_map(|s| s.strip_prefix("mnt_id:"))?.trim();
    let actual = fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    protocol(
        &actual,
        id,
        &fs::read_to_string("/proc/self/mountinfo").ok()?,
    )
}

/// O arquivo acabou de ser criado com O_EXCL. Sem a indicação explícita de
/// tamanho zero, o KIO tenta baixar o temporário vazio via FTP e falha na escrita.
pub(super) fn prepare(file: &File, path: Option<&Path>, mode: u32) -> io::Result<bool> {
    let Some(protocol) = path.and_then(|path| detect(file, path)) else {
        return Ok(false);
    };
    // Ainda vazio: o servidor precisa respeitar a privacidade pedida na criação.
    if file.metadata()?.mode() & 0o7077 & !mode != 0 {
        return Err(mode_error());
    }
    if protocol == Protocol::Ftp {
        file.set_len(0)?;
    }
    Ok(true)
}

fn unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::ENOTTY | libc::EOPNOTSUPP | libc::ENOSYS)
    )
}

fn compatible_mode(wanted: u32, actual: u32) -> bool {
    // O KIO pode manter o modo privado de criação. Não dê acesso adicional
    // nem converta um executável ou um arquivo de leitura em arquivo comum.
    actual == wanted || (actual == 0o600 && wanted & 0o711 == 0o600)
}

fn mode_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        t!(
            "O destino não preserva as permissões deste arquivo.",
            "The destination cannot preserve the permissions of this file."
        ),
    )
}

/// A publicação depende do envio, do tamanho e do modo do temporário.
/// Um servidor sem datas POSIX só pode receber a cópia que mantém a origem.
pub(super) fn finish(
    file: &File,
    length: u64,
    mode: u32,
    keep_source: bool,
    metadata: io::Result<()>,
) -> io::Result<()> {
    if let Err(error) = metadata {
        if !unsupported(&error) {
            return Err(error);
        }
        if !keep_source {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                t!(
                    "O destino não preserva datas ou permissões. A origem foi mantida. Tente copiar o arquivo.",
                    "The destination cannot preserve timestamps or permissions. The source was kept. Try copying the file."
                ),
            ));
        }
    }
    file.sync_all()?;
    let actual = file.metadata()?;
    if actual.len() != length {
        return Err(crate::platform::files::truncated_error());
    }
    if !compatible_mode(mode, actual.mode() & 0o7777) {
        return Err(mode_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_exact_kio_protocol_and_mount_id_match() {
        let mounts = "12 2 0:1 / /run/kio\\040dir rw - fuse.kio-fuse kio-fuse rw\n\
                      13 12 0:2 / /run/kio\\040dir/webdav/server rw - fuse.sshfs sftp rw";
        let check = |path: &str, id| protocol(Path::new(path), id, mounts);
        assert_eq!(
            check("/run/kio dir/ftp/host/file", "12"),
            Some(Protocol::Ftp)
        );
        assert_eq!(
            check("/run/kio dir/smb/guest@host/Projetos/file", "12"),
            Some(Protocol::Smb)
        );
        for path in [
            "/run/kio dir/webdav/server/file",
            "/run/kio dir/webdavs/host/file",
        ] {
            assert_eq!(check(path, "12"), Some(Protocol::WebDav));
        }
        assert_eq!(check("/run/kio dir/webdav/server/file", "13"), None);
        assert_eq!(check("/run/kio dir/webdav/server/file", "1"), None);
        for path in [
            "/run/kio dir/sftp/host/ftp/file",
            "/run/kio dir/sftp/host/smb/file",
            "/run/kio dir/smb2/server/file",
            "/run/kio dir/webdav2/host/file",
            "/other/webdav/file",
        ] {
            assert_eq!(check(path, "12"), None);
        }
    }

    #[test]
    fn fallback_requires_a_copy_and_checks_the_uploaded_file() {
        let file = tempfile::tempfile().unwrap();
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .unwrap();
        file.set_len(13).unwrap();
        let verify = |length, mode, keep, errno| {
            finish(
                &file,
                length,
                mode,
                keep,
                Err(io::Error::from_raw_os_error(errno)),
            )
        };
        for errno in [libc::ENOTTY, libc::EOPNOTSUPP, libc::ENOSYS] {
            verify(13, 0o644, true, errno).unwrap();
            assert!(verify(13, 0o644, false, errno).is_err());
            assert!(verify(14, 0o644, true, errno).is_err());
            assert!(verify(13, 0o444, true, errno).is_err());
            assert!(verify(13, 0o755, true, errno).is_err());
        }
        for errno in [
            libc::EACCES,
            libc::EPERM,
            libc::EIO,
            libc::ENOSPC,
            libc::EROFS,
            libc::ETIMEDOUT,
        ] {
            assert_eq!(
                verify(13, 0o600, true, errno).unwrap_err().raw_os_error(),
                Some(errno)
            );
        }
        assert!(compatible_mode(0o755, 0o755));
        assert!(!compatible_mode(0o600, 0o644));
        assert!(!compatible_mode(0o644, 0o4600));
    }
}
