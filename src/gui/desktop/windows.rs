//! Integração com o desktop Windows: área de transferência de arquivos compatível com o
//! Explorador de Arquivos (`CF_HDROP` + "Preferred DropEffect", que diz se é copiar ou recortar).
use super::{ClipboardFiles, DialogOutcome, DialogPurpose, KwinRule};
use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
const DROPEFFECT_LINK: u32 = 4;

/// Área de transferência aberta; fecha ao sair do escopo.
struct Clipboard;

impl Clipboard {
    /// Outro programa pode estar com ela aberta por um instante: tenta por até 100 ms.
    fn open() -> Option<Self> {
        for _ in 0..10 {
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
        unsafe { CloseClipboard() };
    }
}

fn drop_effect_format() -> u32 {
    let name: Vec<u16> = "Preferred DropEffect".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Copia os bytes para um bloco global móvel, o formato que a área de transferência aceita.
fn global_from_bytes(bytes: &[u8]) -> Option<*mut c_void> {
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
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    let Some(_clipboard) = Clipboard::open() else {
        return false;
    };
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
    let Some(_clipboard) = Clipboard::open() else {
        return ClipboardFiles { paths: Vec::new(), cut: false, readable: false };
    };
    let mut paths = Vec::new();
    let mut cut = false;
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
    paths.retain(|p| p.exists());
    ClipboardFiles { paths, cut, readable: true }
}

// shortcut: sem diálogo nativo de pasta/arquivo; a interface pede o caminho em um campo próprio.
// Trocar por IFileDialog na etapa de integração com o sistema.
pub(super) fn run_dialog(
    tx: mpsc::Sender<DialogOutcome>,
    ctx: eframe::egui::Context,
    _title: String,
    start: PathBuf,
    purpose: DialogPurpose,
    _save: bool,
) {
    let _ = tx.send(DialogOutcome::Unavailable(purpose, start));
    ctx.request_repaint();
}

// shortcut: ainda não cria atalho no Menu Iniciar; entra na etapa de integração com o sistema.
pub fn install_desktop_integration() {}

// shortcut: arrastar para fora exige ser origem OLE (DoDragDrop); entra na etapa de integração.
pub fn start_external_drag(_paths: &[PathBuf]) -> Result<(), String> {
    Err(t!(
        "Arrastar para outros programas ainda não está disponível no Windows. Use Copiar e cole no outro programa.",
        "Dragging to other programs is not available on Windows yet. Use Copy and paste in the other program."
    )
    .to_string())
}

/// No Windows não há escolha entre X11 e Wayland.
/// O `on_exit` do eframe muda de assinatura com o motor de desenho: com DirectX (o daqui) ele
/// não recebe nada. Gera o método chamando o método sem argumentos indicado.
macro_rules! on_exit_hook {
    ($method:ident) => {
        fn on_exit(&mut self) {
            self.$method();
        }
    };
}
pub(crate) use on_exit_hook;

pub fn event_loop_hook(_prefer_x11: bool) -> Option<eframe::EventLoopBuilderHook> {
    None
}

/// No Windows a janela lê e define a própria posição, como no X11.
pub fn running_on_x11(_prefer_x11: bool) -> bool {
    true
}

/// As regras de janela do KWin só existem no KDE Plasma.
pub fn kwin_rule_state() -> KwinRule {
    KwinRule::Missing
}

pub fn is_kde() -> bool {
    false
}

pub fn create_kwin_rule(_title_prefix: &str, _x: i32, _y: i32) -> Result<bool, String> {
    Err(t!("Esta opção usa as regras de janela do KDE Plasma.", "This option uses KDE Plasma window rules.").into())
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
