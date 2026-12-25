//! Arrasto de arquivos do GT Files para outros programas.
use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use ::windows::Win32::Graphics::Gdi::ScreenToClient;
use ::windows::Win32::System::Com::IDataObject;
use ::windows::Win32::System::Ole::{DROPEFFECT, IDropSource};
use ::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use ::windows::Win32::UI::Shell::{
    BHID_DataObject, DefSubclassProc, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists,
    SHDoDragDrop, SetWindowSubclass,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, PostMessageW, WM_APP, WM_LBUTTONUP, WM_MOUSEMOVE,
};
use ::windows::core::{HSTRING, Result as ComResult};
use std::path::PathBuf;
use std::sync::Mutex;

use super::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, app_window};

/// Mensagem particular da janela: "comece agora o arrasto do sistema".
const WM_GT_DRAG_OUT: u32 = WM_APP + 0x47;
/// Os itens do arrasto pedido, até a mensagem chegar.
static DRAG_OUT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// O arrasto de itens saiu da janela com o botão apertado: o Windows assume (os mesmos dados que
/// o Explorador oferece, então qualquer programa aceita). Devolve `true` se o pedido foi feito.
///
/// O arrasto do sistema roda um laço de mensagens próprio até o botão ser solto. Começá-lo aqui,
/// no meio do desenho de um quadro, faria o Windows pedir outro quadro com este ainda aberto; por
/// isso o pedido vai como mensagem para a própria janela e o arrasto começa quando ela chega.
pub fn drag_out_of_window(paths: &[PathBuf]) -> bool {
    let Some(window) = app_window() else {
        return false;
    };
    // Instalar de novo o mesmo tratador só atualiza: não empilha.
    // SAFETY: a janela é deste programa e o tratador vive enquanto ele roda.
    if !unsafe { SetWindowSubclass(window, Some(drag_out_proc), 1, 0) }.as_bool() {
        return false;
    }
    *DRAG_OUT.lock().unwrap_or_else(|e| e.into_inner()) = paths.to_vec();
    // SAFETY: a mensagem não leva ponteiros.
    unsafe { PostMessageW(Some(window), WM_GT_DRAG_OUT, WPARAM(0), LPARAM(0)) }.is_ok()
}

unsafe extern "system" fn drag_out_proc(
    window: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg != WM_GT_DRAG_OUT {
        // SAFETY: repassa ao próximo tratador o que o sistema entregou a este.
        return unsafe { DefSubclassProc(window, msg, wparam, lparam) };
    }
    let paths = std::mem::take(&mut *DRAG_OUT.lock().unwrap_or_else(|e| e.into_inner()));
    let _ = system_drag(window, &paths);
    // O sistema ficou com o botão do mouse até o fim; a janela nunca viu ele ser solto. Avisa,
    // senão a interface segue achando que o arrasto continua. O egui só aceita o soltar com a
    // posição do ponteiro conhecida, e ela se perdeu quando o ponteiro saiu: vai um movimento
    // antes, com a posição real (fora da janela, então o sistema avisa a saída logo depois).
    let mut point = POINT::default();
    // SAFETY: `point` é uma variável local, e as mensagens levam a posição por valor.
    unsafe {
        let _ = GetCursorPos(&mut point);
        let _ = ScreenToClient(window, &mut point);
        let at = LPARAM((((point.y as u16) as isize) << 16) | (point.x as u16) as isize);
        let _ = PostMessageW(Some(window), WM_MOUSEMOVE, WPARAM(0), at);
        let _ = PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), at);
    }
    LRESULT(0)
}

/// Arrasta `paths` com o arrasto do próprio Windows e só volta quando o botão é solto. Quem
/// recebe decide entre copiar, mover e criar atalho, como ao arrastar do Explorador.
fn system_drag(window: HWND, paths: &[PathBuf]) -> ComResult<()> {
    let ids: Vec<*mut ITEMIDLIST> = paths
        .iter()
        // SAFETY: o caminho é uma string terminada em NUL que vive até o fim da chamada.
        .map(|path| unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) })
        .filter(|id| !id.is_null())
        .collect();
    // SAFETY: as listas só são liberadas abaixo, e os objetos COM vivem até o fim do bloco.
    let result = (|| unsafe {
        let list: Vec<*const ITEMIDLIST> = ids.iter().map(|id| id.cast_const()).collect();
        if list.is_empty() {
            return Ok(());
        }
        let data: IDataObject =
            SHCreateShellItemArrayFromIDLists(&list)?.BindToHandler(None, &BHID_DataObject)?;
        let effects = DROPEFFECT(DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
        SHDoDragDrop(Some(window), &data, None::<&IDropSource>, effects).map(drop)
    })();
    for id in ids {
        // SAFETY: a lista veio de `ILCreateFromPathW` e é liberada uma vez só.
        unsafe { ILFree(Some(id)) };
    }
    result
}
