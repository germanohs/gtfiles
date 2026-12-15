//! Integração com o Finder e os painéis de arquivo do AppKit.
use super::{ClipboardFiles, DialogOutcome, DialogPurpose, KwinRule};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel,
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSSavePanel,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::mpsc;

// O egui precisa entregar ⌘V mesmo quando só há URLs de arquivos, sem texto.
pub const EGUI_CLIPBOARD_KEYS: bool = false;

thread_local! {
    // O Finder escolhe copiar ou mover ao colar. O recorte é local ao GT Files e
    // só vale uma vez, enquanto ninguém tiver substituído a oferta no sistema.
    static LOCAL_CUT: Cell<Option<(isize, Vec<PathBuf>)>> = const { Cell::new(None) };
}

pub fn clipboard_copy_paths(paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut urls = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(url) = NSURL::from_file_path(path) else {
            return false;
        };
        urls.push(ProtocolObject::from_retained(url));
    }

    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    let written = board.writeObjects(&NSArray::from_retained_slice(&urls));
    LOCAL_CUT.set((written && cut).then(|| (board.changeCount(), paths.to_vec())));
    written
}

fn local_file_path(url: &NSURL) -> Option<PathBuf> {
    if !url.isFileURL()
        || url.host().is_some_and(|host| {
            let name = host.to_string();
            !name.is_empty() && !name.eq_ignore_ascii_case("localhost")
        })
    {
        return None;
    }
    url.to_file_path().filter(|p| p.is_absolute())
}

fn clipboard_contents(items: &NSArray<NSPasteboardItem>, generation: isize) -> ClipboardFiles {
    // Somente o tipo de arquivo do AppKit. Colar um caminho como texto não
    // dispara uma transferência, mesmo que ele comece com "file://".
    // SAFETY: constante imutável do AppKit, válida durante toda a execução.
    let file_url = unsafe { NSPasteboardTypeFileURL };
    let paths: Vec<_> = items
        .iter()
        .filter_map(|item| {
            let raw = item.stringForType(file_url)?;
            let url = NSURL::URLWithString(&raw)?;
            local_file_path(&url)
        })
        .collect();
    // Uma mudança durante a gravação não pode transformar arquivos de outro app em recorte.
    let cut = LOCAL_CUT.take().is_some_and(|(stamp, original)| {
        stamp == generation && original == paths && !paths.is_empty() && paths.len() == items.len()
    });
    ClipboardFiles {
        paths,
        cut,
        readable: true,
    }
}

pub fn clipboard_read_files() -> ClipboardFiles {
    let board = NSPasteboard::generalPasteboard();
    let generation = board.changeCount();
    if let Some(items) = board.pasteboardItems() {
        let files = clipboard_contents(&items, generation);
        if board.changeCount() == generation {
            return files;
        }
    }
    ClipboardFiles {
        paths: Vec::new(),
        cut: false,
        readable: false,
    }
}

/// Executado na thread principal do AppKit. A resposta chega pelo canal do
/// egui sem iniciar um segundo laço de eventos durante o desenho do quadro.
pub(super) fn run_dialog(
    tx: mpsc::Sender<DialogOutcome>,
    ctx: eframe::egui::Context,
    title: String,
    start: PathBuf,
    purpose: DialogPurpose,
    save: bool,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        let _ = tx.send(DialogOutcome::Unavailable(purpose, start));
        ctx.request_repaint();
        return;
    };
    let panel = if save {
        let panel = NSSavePanel::savePanel(mtm);
        if let Some(name) = start.file_name().and_then(|name| name.to_str()) {
            panel.setNameFieldStringValue(&NSString::from_str(name));
        }
        panel
    } else {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setAllowsMultipleSelection(false);
        panel.into_super()
    };
    panel.setMessage(Some(&NSString::from_str(&title)));
    panel.setCanCreateDirectories(true);
    let directory = if save {
        start.parent()
    } else {
        Some(start.as_path())
    };
    if let Some(url) = directory.and_then(NSURL::from_directory_path) {
        panel.setDirectoryURL(Some(&url));
    }

    // O bloco do AppKit implementa Fn. Retirar a solicitação uma vez evita
    // clonar a lista de arquivos e solta a referência ao painel ao fechar.
    let pending = Cell::new(Some((panel.clone(), purpose, start)));
    let completion = RcBlock::new(move |result: NSModalResponse| {
        let Some((panel, purpose, start)) = pending.take() else {
            return;
        };
        let outcome = if result == NSModalResponseCancel {
            DialogOutcome::Cancelled
        } else if result == NSModalResponseOK
            && let Some(path) = panel.URL().and_then(|url| local_file_path(&url))
        {
            DialogOutcome::Picked(purpose, path)
        } else {
            DialogOutcome::Unavailable(purpose, start)
        };
        let _ = tx.send(outcome);
        ctx.request_repaint();
    });
    if let Some(parent) = NSApplication::sharedApplication(mtm).keyWindow() {
        panel.beginSheetModalForWindow_completionHandler(&parent, &completion);
    } else {
        panel.beginWithCompletionHandler(&completion);
    }
}

// O ícone e o identificador já vêm no pacote .app.
pub fn install_desktop_integration() {}

macro_rules! on_exit_hook {
    ($method:ident) => {
        fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
            self.$method();
        }
    };
}
pub(crate) use on_exit_hook;

pub fn event_loop_hook(_prefer_x11: bool) -> Option<eframe::EventLoopBuilderHook> {
    None
}

pub fn running_on_x11(_prefer_x11: bool) -> bool {
    false
}

pub fn kwin_rule_state() -> KwinRule {
    KwinRule::Missing
}

pub fn is_kde() -> bool {
    false
}

pub fn create_kwin_rule(_title_prefix: &str, _x: i32, _y: i32) -> Result<bool, String> {
    Err(t!(
        "Esta opção usa as regras de janela do KDE Plasma.",
        "This option uses KDE Plasma window rules."
    )
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_expires_on_paste_or_replacement_and_plain_text_never_moves_files() {
        objc2::rc::autoreleasepool(|_| {
            // Itens em memória, sem alterar a área de transferência de quem roda os testes.
            let raw = NSString::from_str("file:///tmp/GT%20Files");
            let file = NSPasteboardItem::new();
            let text = NSPasteboardItem::new();
            // SAFETY: tipos imutáveis do AppKit.
            let (file_type, text_type) = unsafe {
                (
                    NSPasteboardTypeFileURL,
                    objc2_app_kit::NSPasteboardTypeString,
                )
            };
            assert!(file.setString_forType(&raw, file_type));
            assert!(text.setString_forType(&raw, text_type));
            let files = NSArray::from_retained_slice(&[file]);
            let strings = NSArray::from_retained_slice(&[text]);
            assert!(clipboard_contents(&strings, 1).paths.is_empty());
            LOCAL_CUT.set(Some((2, vec![PathBuf::from("/tmp/outro")])));
            assert!(!clipboard_contents(&files, 2).cut);
            LOCAL_CUT.set(Some((2, vec![PathBuf::from("/tmp/GT Files")])));
            let first = clipboard_contents(&files, 2);
            assert_eq!(first.paths, [PathBuf::from("/tmp/GT Files")]);
            assert!(first.cut);
            assert!(!clipboard_contents(&files, 2).cut);
            LOCAL_CUT.set(Some((3, vec![PathBuf::from("/tmp/GT Files")])));
            assert!(!clipboard_contents(&files, 4).cut);
        });
    }

    #[test]
    fn accepts_only_local_file_urls_and_preserves_special_characters() {
        objc2::rc::autoreleasepool(|_| {
            let path = PathBuf::from("/tmp/GT Files #1 % + \n😀.txt");
            let url = NSURL::from_file_path(&path).unwrap();
            let encoded = url.absoluteString().unwrap();
            let decoded = NSURL::URLWithString(&encoded).unwrap();
            assert_eq!(local_file_path(&decoded), Some(path));
            for raw in [
                "https://example.com/tmp/file",
                "file://example.com/tmp/file",
                "/tmp/file",
            ] {
                let url = NSURL::URLWithString(&NSString::from_str(raw)).unwrap();
                assert_eq!(local_file_path(&url), None);
            }
        });
    }
}
