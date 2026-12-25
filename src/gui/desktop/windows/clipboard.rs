//! Área de transferência de arquivos compatível com o Explorador (`CF_HDROP` + "Preferred
//! DropEffect", que diz se é copiar ou recortar).
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use super::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
use crate::gui::desktop::ClipboardFiles;

const CF_HDROP: u32 = 15;

/// Área de transferência aberta; fecha ao sair do escopo.
struct Clipboard;

impl Clipboard {
    /// Outro programa pode estar com ela aberta por um instante: tenta por até 100 ms.
    fn open() -> Option<Self> {
        for _ in 0..10 {
            // SAFETY: a área pode ser aberta sem uma janela dona.
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Some(Self);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: só existe um `Clipboard` depois que `OpenClipboard` deu certo.
        unsafe { CloseClipboard() };
    }
}

fn drop_effect_format() -> u32 {
    let name: Vec<u16> = "Preferred DropEffect"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` termina em NUL.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Copia os bytes para um bloco global móvel, o formato que a área de transferência aceita.
fn global_from_bytes(bytes: &[u8]) -> Option<*mut c_void> {
    // SAFETY: o bloco tem `bytes.len()` bytes e fica travado durante a cópia.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if handle.is_null() {
            return None;
        }
        let ptr = GlobalLock(handle) as *mut u8;
        if ptr.is_null() {
            GlobalFree(handle);
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        GlobalUnlock(handle);
        Some(handle)
    }
}

/// `DROPFILES` (20 bytes) seguido dos caminhos em UTF-16, cada um com NUL, e um NUL a mais no fim.
fn dropfiles_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&20u32.to_le_bytes()); // pFiles: onde começa a lista
    data.extend_from_slice(&[0u8; 8]); // pt
    data.extend_from_slice(&0u32.to_le_bytes()); // fNC
    data.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for path in paths {
        for unit in path.as_os_str().encode_wide().chain(std::iter::once(0)) {
            data.extend_from_slice(&unit.to_le_bytes());
        }
    }
    data.extend_from_slice(&[0, 0]);
    data
}

/// Publica os caminhos na área de transferência do sistema, do jeito que o Explorador entende:
/// "Recortar" no GT Files + "Colar" no Explorador MOVE. Retorna `false` se não deu.
pub fn clipboard_copy_paths(paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY | DROPEFFECT_LINK
    };
    let Some(_clipboard) = Clipboard::open() else {
        return false;
    };
    // SAFETY: a área está aberta (`_clipboard`), e cada bloco tem um só dono depois de cada chamada.
    unsafe {
        EmptyClipboard();
        let Some(files) = global_from_bytes(&dropfiles_bytes(paths)) else {
            return false;
        };
        // Se a área de transferência aceita o bloco, ele passa a ser dela; senão, é nosso.
        if SetClipboardData(CF_HDROP, files).is_null() {
            GlobalFree(files);
            return false;
        }
        if let Some(block) = global_from_bytes(&effect.to_le_bytes())
            && SetClipboardData(drop_effect_format(), block).is_null()
        {
            GlobalFree(block);
        }
    }
    true
}

/// Lê arquivos da área de transferência (só `CF_HDROP`; texto comum nunca vira cópia de arquivo
/// por engano). Detecta "Recortar" do Explorador pelo "Preferred DropEffect".
pub fn clipboard_read_files() -> ClipboardFiles {
    let Some(clipboard) = Clipboard::open() else {
        return ClipboardFiles {
            paths: Vec::new(),
            cut: false,
            readable: false,
        };
    };
    let mut paths = Vec::new();
    let mut cut = false;
    // SAFETY: a área está aberta (`clipboard`), e cada leitura respeita o tamanho do seu bloco.
    unsafe {
        let drop = GetClipboardData(CF_HDROP);
        if !drop.is_null() {
            let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            for index in 0..count {
                let len = DragQueryFileW(drop, index, null_mut(), 0) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, index, buf.as_mut_ptr(), buf.len() as u32) as usize;
                paths.push(PathBuf::from(OsString::from_wide(&buf[..got.min(len)])));
            }
            let effect = GetClipboardData(drop_effect_format());
            if !effect.is_null() && GlobalSize(effect) >= 4 {
                let ptr = GlobalLock(effect) as *const u32;
                if !ptr.is_null() {
                    cut = (ptr.read_unaligned() & DROPEFFECT_MOVE) != 0;
                    GlobalUnlock(effect);
                }
            }
        }
    }
    // Libera a área de transferência antes de tocar em caminhos de rede lentos.
    drop(clipboard);
    paths.retain(|p| p.exists());
    ClipboardFiles {
        paths,
        cut,
        readable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropfiles_block_has_header_and_double_nul() {
        let data = dropfiles_bytes(&[PathBuf::from("C:\\a"), PathBuf::from("D:\\b")]);
        assert_eq!(&data[..4], &20u32.to_le_bytes());
        assert_eq!(&data[16..20], &1u32.to_le_bytes());
        // 20 de cabeçalho + ("C:\a" + NUL) + ("D:\b" + NUL) + NUL final, 2 bytes por unidade.
        assert_eq!(data.len(), 20 + (5 + 5 + 1) * 2);
        assert_eq!(&data[data.len() - 4..], &[0, 0, 0, 0]);
    }
}
