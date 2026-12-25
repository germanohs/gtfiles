//! Fluxos alternativos de dados do NTFS.
use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_SEQUENTIAL_ONLY,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_READ_DATA, FILE_SHARE_READ, FILE_STREAM_INFO, FILE_WRITE_DATA, FileStreamInfo,
    GetFileInformationByHandleEx,
};

use super::{SHARE_ALL, WindowsNativeCopier};
use crate::core::operation_progress::CancelToken;
use crate::platform::files::cancelled_error;
use crate::platform::windows::nt;

impl WindowsNativeCopier {
    /// Leva os fluxos alternativos de dados da origem (a marca de "veio da internet", por
    /// exemplo), como o Explorador e o robocopy levam. Onde a origem não os lista ou o destino não
    /// os guarda (FAT, exFAT), a cópia segue só com o conteúdo, como a cópia do próprio Windows.
    pub(super) fn copy_named_streams(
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
            // SAFETY: `block` tem `bytes` bytes e o alinhamento que a estrutura pede.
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
