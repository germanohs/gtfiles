//! Integração com o desktop Windows: área de transferência de arquivos compatível com o
//! Explorador de Arquivos (`CF_HDROP` + "Preferred DropEffect", que diz se é copiar ou recortar)
//! os diálogos do próprio sistema para escolher pasta e salvar arquivo, o atalho no Menu Iniciar
//! e o arrasto de arquivos para outros programas.
use super::{ClipboardFiles, DialogKind, DialogOutcome, DialogPurpose};
use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, LRESULT, POINT, WPARAM};
use ::windows::Win32::Graphics::Gdi::ScreenToClient;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IDataObject, IPersistFile, STGM_READ,
};
use ::windows::Win32::System::Ole::{DROPEFFECT, IDropSource};
use ::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use ::windows::Win32::UI::Shell::{
    BHID_DataObject, DefSubclassProc, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    FileOpenDialog, FileSaveDialog, IFileDialog, ILCreateFromPathW, ILFree, IShellItem,
    IShellLinkW, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
    SIGDN_FILESYSPATH, SetWindowSubclass, ShellLink,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_APP,
    WM_LBUTTONUP, WM_MOUSEMOVE,
};
use ::windows::core::{HSTRING, Interface, Result as ComResult};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Mutex, mpsc};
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
    let name: Vec<u16> = "Preferred DropEffect"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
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
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY | DROPEFFECT_LINK
    };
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
    let Some(clipboard) = Clipboard::open() else {
        return ClipboardFiles {
            paths: Vec::new(),
            cut: false,
            readable: false,
        };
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
    // Libera a área de transferência antes de tocar em caminhos de rede lentos.
    drop(clipboard);
    paths.retain(|p| p.exists());
    ClipboardFiles {
        paths,
        cut,
        readable: true,
    }
}

/// COM ligado nesta thread; desliga ao sair do escopo.
struct Com;

impl Com {
    fn init() -> Option<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// Diálogo do Explorador para escolher uma pasta, abrir ou salvar um arquivo.
fn build_dialog(title: &str, start: &Path, kind: DialogKind) -> ComResult<IFileDialog> {
    unsafe {
        let save = kind == DialogKind::SaveFile;
        let class = if save {
            &FileSaveDialog
        } else {
            &FileOpenDialog
        };
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        match kind {
            DialogKind::Folder => options |= FOS_PICKFOLDERS,
            DialogKind::OpenFile => options |= FOS_FILEMUSTEXIST,
            DialogKind::SaveFile => {}
        }
        dialog.SetOptions(options)?;
        let folder = if save { start.parent() } else { Some(start) };
        // Pasta inicial que não existe mais: o diálogo abre onde o sistema preferir.
        if let Some(folder) = folder
            && let Ok(item) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)
        {
            dialog.SetFolder(&item)?;
        }
        if save && let Some(name) = start.file_name() {
            dialog.SetFileName(&HSTRING::from(name))?;
        }
        Ok(dialog)
    }
}

/// O caminho que o diálogo tem como resposta (a pasta ou o arquivo escolhido).
fn dialog_result(dialog: &IFileDialog) -> ComResult<PathBuf> {
    unsafe {
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0 as *const c_void));
        Ok(path)
    }
}

/// A janela do GT Files, para o diálogo abrir na frente dela: o clique que pediu o diálogo
/// acabou de acontecer nela.
fn app_window() -> Option<HWND> {
    unsafe {
        let window = GetForegroundWindow();
        let mut process = 0u32;
        GetWindowThreadProcessId(window, Some(&mut process));
        (!window.is_invalid() && process == std::process::id()).then_some(window)
    }
}

/// Mostra o diálogo e espera a resposta. `Ok(None)`: a pessoa cancelou.
fn show_dialog(title: &str, start: &Path, kind: DialogKind) -> ComResult<Option<PathBuf>> {
    let dialog = build_dialog(title, start, kind)?;
    match unsafe { dialog.Show(app_window()) } {
        Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
        shown => shown.and_then(|()| dialog_result(&dialog)).map(Some),
    }
}

/// Em uma thread à parte, para a janela continuar viva enquanto o diálogo está aberto. Se o
/// sistema não entregar o diálogo, a interface pede o caminho em um campo próprio.
pub(super) fn run_dialog(
    tx: mpsc::Sender<DialogOutcome>,
    ctx: eframe::egui::Context,
    title: String,
    start: PathBuf,
    purpose: DialogPurpose,
    kind: DialogKind,
) {
    std::thread::spawn(move || {
        let shown = Com::init().and_then(|_com| show_dialog(&title, &start, kind).ok());
        let outcome = match shown {
            Some(Some(path)) => DialogOutcome::Picked(purpose, path),
            Some(None) => DialogOutcome::Cancelled,
            None => DialogOutcome::Unavailable(purpose, start),
        };
        let _ = tx.send(outcome);
        ctx.request_repaint();
    });
}

/// Grava o atalho `link` apontando para `exe` (o ícone é o do próprio executável). Um atalho
/// que já aponta para lá não é regravado.
fn write_shortcut(link: &Path, exe: &Path) -> ComResult<()> {
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shortcut.cast()?;
        let mut target = [0u16; 1024];
        if file.Load(&HSTRING::from(link), STGM_READ).is_ok()
            && shortcut.GetPath(&mut target, null_mut(), 0).is_ok()
        {
            let len = target
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(target.len());
            if Path::new(&OsString::from_wide(&target[..len])) == exe {
                return Ok(());
            }
        }
        shortcut.SetPath(&HSTRING::from(exe))?;
        if let Some(parent) = link.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        file.Save(&HSTRING::from(link), true)
    }
}

/// A Segoe UI tem hebraico e árabe (só é pedida quando a fonte principal não tem).
pub fn script_font(_lang: &str) -> Option<PathBuf> {
    let windir =
        std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    Some(windir.join("Fonts").join("segoeui.ttf"))
}

/// Atalho "GT Files" no Menu Iniciar de quem abriu o programa (só para o binário release). Roda
/// em segundo plano para não atrasar a abertura da janela.
pub fn install_desktop_integration() {
    std::thread::spawn(|| {
        let (Ok(exe), Some(appdata)) = (std::env::current_exe(), std::env::var_os("APPDATA"))
        else {
            return;
        };
        let path = exe.to_string_lossy();
        if [r"\deps\", r"\examples\", r"\debug\"]
            .iter()
            .any(|dir| path.contains(dir))
        {
            return;
        }
        let link =
            PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\GT Files.lnk");
        if let Some(_com) = Com::init() {
            let _ = write_shortcut(&link, &exe);
        }
    });
}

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
    if !unsafe { SetWindowSubclass(window, Some(drag_out_proc), 1, 0) }.as_bool() {
        return false;
    }
    *DRAG_OUT.lock().unwrap_or_else(|e| e.into_inner()) = paths.to_vec();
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
        return unsafe { DefSubclassProc(window, msg, wparam, lparam) };
    }
    let paths = std::mem::take(&mut *DRAG_OUT.lock().unwrap_or_else(|e| e.into_inner()));
    let _ = system_drag(window, &paths);
    // O sistema ficou com o botão do mouse até o fim; a janela nunca viu ele ser solto. Avisa,
    // senão a interface segue achando que o arrasto continua. O egui só aceita o soltar com a
    // posição do ponteiro conhecida, e ela se perdeu quando o ponteiro saiu: vai um movimento
    // antes, com a posição real (fora da janela, então o sistema avisa a saída logo depois).
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    let _ = unsafe { ScreenToClient(window, &mut point) };
    let at = LPARAM((((point.y as u16) as isize) << 16) | (point.x as u16) as isize);
    let _ = unsafe { PostMessageW(Some(window), WM_MOUSEMOVE, WPARAM(0), at) };
    let _ = unsafe { PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), at) };
    LRESULT(0)
}

/// Arrasta `paths` com o arrasto do próprio Windows e só volta quando o botão é solto. Quem
/// recebe decide entre copiar, mover e criar atalho, como ao arrastar do Explorador.
fn system_drag(window: HWND, paths: &[PathBuf]) -> ComResult<()> {
    let ids: Vec<*mut ITEMIDLIST> = paths
        .iter()
        .map(|path| unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) })
        .filter(|id| !id.is_null())
        .collect();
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
        unsafe { ILFree(Some(id)) };
    }
    result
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

    /// O diálogo de verdade, na tela: só roda em uma sessão com área de trabalho
    /// (`--ignored`). Abre o de escolher pasta, espera a janela aparecer e a fecha; a resposta
    /// tem de ser "cancelado".
    #[test]
    #[ignore]
    fn folder_dialog_opens_on_screen_and_reports_cancel() {
        use ::windows::Win32::Foundation::{LPARAM, WPARAM};
        use ::windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};

        let title = format!("GT Files teste {}", std::process::id());
        let (tx, rx) = mpsc::channel();
        run_dialog(
            tx,
            eframe::egui::Context::default(),
            title.clone(),
            std::env::temp_dir(),
            DialogPurpose::CopyTo(Vec::new()),
            DialogKind::Folder,
        );
        let mut seen = false;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(window) = unsafe { FindWindowW(None, &HSTRING::from(title.as_str())) } {
                seen = true;
                unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
                break;
            }
        }
        assert!(seen, "a janela do diálogo não apareceu");
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(DialogOutcome::Cancelled) => {}
            Ok(DialogOutcome::Picked(_, path)) => panic!("escolheu {}", path.display()),
            Ok(DialogOutcome::Unavailable(..)) => panic!("o sistema não entregou o diálogo"),
            Err(err) => panic!("sem resposta: {err}"),
        }
    }

    /// Tudo menos mostrar: o diálogo nasce, aceita as opções e a pasta inicial, e o de salvar
    /// guarda o nome sugerido. E o atalho do Menu Iniciar, gravado em uma pasta de teste.
    #[test]
    fn system_dialogs_and_shortcut_are_built() {
        let _com = Com::init().expect("COM");
        let temp = std::env::temp_dir();
        let pick = build_dialog("Escolha a pasta", &temp, DialogKind::Folder).unwrap();
        unsafe {
            assert!(
                pick.GetOptions()
                    .unwrap()
                    .contains(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            );
            let folder = pick
                .GetFolder()
                .unwrap()
                .GetDisplayName(SIGDN_FILESYSPATH)
                .unwrap();
            assert_eq!(
                std::fs::canonicalize(OsString::from_wide(folder.as_wide())).unwrap(),
                std::fs::canonicalize(&temp).unwrap()
            );
            CoTaskMemFree(Some(folder.0 as *const c_void));

            let open = build_dialog("Abrir", &temp, DialogKind::OpenFile).unwrap();
            assert!(open.GetOptions().unwrap().contains(FOS_FILEMUSTEXIST));
            assert!(!open.GetOptions().unwrap().contains(FOS_PICKFOLDERS));

            let save =
                build_dialog("Salvar", &temp.join("lista.txt"), DialogKind::SaveFile).unwrap();
            let name = save.GetFileName().unwrap();
            assert_eq!(name.to_string().unwrap(), "lista.txt");
            CoTaskMemFree(Some(name.0 as *const c_void));
        }
        // O atalho guarda o executável e não é regravado sem necessidade.
        let link = temp.join(format!("gt-atalho-{}.lnk", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        write_shortcut(&link, &exe).unwrap();
        let written = std::fs::metadata(&link).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(30));
        write_shortcut(&link, &exe).unwrap();
        assert_eq!(
            std::fs::metadata(&link).unwrap().modified().unwrap(),
            written
        );
        write_shortcut(&link, &temp.join("outro.exe")).unwrap();
        assert_ne!(
            std::fs::metadata(&link).unwrap().modified().unwrap(),
            written
        );
        std::fs::remove_file(&link).unwrap();
        // Uma pasta inicial que não existe não impede o diálogo.
        build_dialog(
            "Escolha a pasta",
            Path::new(r"C:\gt-nao-existe\x"),
            DialogKind::Folder,
        )
        .unwrap();
    }
}
