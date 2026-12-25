//! Integração com o desktop Windows: os diálogos do próprio sistema para escolher pasta e salvar
//! arquivo e o atalho no Menu Iniciar.
mod clipboard;
mod drag;

use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use ::windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
    IFileDialog, IShellItem, IShellLinkW, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    ShellLink,
};
use ::windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use ::windows::core::{HSTRING, Interface, Result as ComResult};
use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::mpsc;

pub use self::clipboard::{clipboard_copy_paths, clipboard_read_files};
pub use self::drag::drag_out_of_window;
use super::{DialogKind, DialogOutcome, DialogPurpose};

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;
const DROPEFFECT_LINK: u32 = 4;

/// COM ligado nesta thread; desliga ao sair do escopo.
struct Com;

impl Com {
    fn init() -> Option<Self> {
        // SAFETY: vale para esta thread, e o `Drop` desfaz.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: só existe um `Com` depois que `CoInitializeEx` deu certo.
        unsafe { CoUninitialize() };
    }
}

/// Diálogo do Explorador para escolher uma pasta, abrir ou salvar um arquivo.
fn build_dialog(title: &str, start: &Path, kind: DialogKind) -> ComResult<IFileDialog> {
    // SAFETY: quem chama já iniciou o COM nesta thread, e cada texto vive até o fim da sua chamada.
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
    // SAFETY: `name` é um texto do sistema terminado em NUL, liberado uma vez só, depois de copiado.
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
    // SAFETY: `process` é uma variável local, e uma janela inválida só deixa ela em zero.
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
    // SAFETY: o diálogo foi criado nesta mesma thread.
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
    // SAFETY: quem chama já iniciou o COM nesta thread; `target` e os textos vivem até o fim das chamadas.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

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
            // SAFETY: o título é um texto terminado em NUL que vive até o fim da chamada.
            if let Ok(window) = unsafe { FindWindowW(None, &HSTRING::from(title.as_str())) } {
                seen = true;
                // SAFETY: a mensagem não leva ponteiros.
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
        // SAFETY: o COM está iniciado (`_com`) e o texto é liberado uma vez só, depois de lido.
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
