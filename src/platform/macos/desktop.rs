//! Integração com os aplicativos e o Terminal do macOS.
pub use super::storage::list_mounted_volumes;
use crate::i18n::{Lang, from_locale};
use crate::platform::types::InstalledApp;
use objc2_foundation::NSLocale;
use std::io;
use std::path::Path;
use std::process::Command;

pub fn system_language() -> Lang {
    // O Finder não precisa definir LANG para inicializar um aplicativo.
    objc2::rc::autoreleasepool(|_| {
        NSLocale::preferredLanguages()
            .firstObject()
            .map_or(Lang::En, |name| from_locale(&name.to_string()))
    })
}

fn run(cmd: &mut Command) -> io::Result<()> {
    let output = cmd.output()?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    if error.trim().is_empty() {
        Err(io::Error::other(output.status.to_string()))
    } else {
        Err(io::Error::other(error.trim().to_owned()))
    }
}

/// Caminhos absolutos são argumentos de arquivo, mesmo se o nome começar por '-'.
pub fn open_with_default_app(path: &Path) -> io::Result<()> {
    run(Command::new("/usr/bin/open").arg(std::path::absolute(path)?))
}

fn open_with(app: &Path, path: &Path) -> io::Result<()> {
    run(Command::new("/usr/bin/open")
        .arg("-a")
        .arg(std::path::absolute(app)?)
        .arg(std::path::absolute(path)?))
}

pub fn launch_app_with_file(app: &InstalledApp, path: &Path) -> io::Result<()> {
    open_with(Path::new(&app.exec), path)
}

#[cfg(feature = "gui")]
pub fn list_apps_for_file(path: &Path) -> Vec<InstalledApp> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSURL;

    let Some(file) = NSURL::from_file_path(path) else {
        return Vec::new();
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let urls = if objc2::available!(macos = 12.0) {
        workspace.URLsForApplicationsToOpenURL(&file).to_vec()
    } else {
        workspace
            .URLForApplicationToOpenURL(&file)
            .into_iter()
            .collect()
    };
    let mut apps: Vec<_> = urls
        .into_iter()
        .filter_map(|url| {
            let bundle = url.to_file_path()?;
            let name = bundle.file_stem()?.to_str()?.to_owned();
            let exec = bundle.to_str()?.to_owned();
            Some(InstalledApp {
                id: exec.clone(),
                name,
                description: Some(exec.clone()),
                exec,
            })
        })
        .collect();
    apps.sort_by(|a, b| crate::core::models::compare_ci(&a.name, &b.name));
    apps
}

#[cfg(feature = "gui")]
pub fn open_with_system_dialog(path: &Path) -> io::Result<()> {
    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSArray, NSString, NSURL};
    use std::cell::Cell;

    let mtm = MainThreadMarker::new().ok_or_else(|| {
        io::Error::other(t!(
            "Abra o diálogo na thread principal.",
            "Open the dialog on the main thread."
        ))
    })?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setDirectoryURL(NSURL::from_directory_path("/Applications").as_deref());
    panel.setTreatsFilePackagesAsDirectories(false);
    panel.setCanChooseDirectories(false);
    panel.setCanChooseFiles(true);
    panel.setAllowsMultipleSelection(false);
    panel.setMessage(Some(&NSString::from_str(t!(
        "Escolha um aplicativo",
        "Choose an application"
    ))));
    // Compatível também com o AppKit anterior a UTType.
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&[NSString::from_str(
        "app",
    )])));

    // Evita um laço de eventos aninhado no quadro atual do egui.
    let pending = Cell::new(Some((panel.clone(), path.to_owned())));
    let completion = RcBlock::new(move |response: NSModalResponse| {
        if let Some((panel, path)) = pending.take()
            && response == NSModalResponseOK
            && let Some(bundle) = panel.URL().and_then(|url| url.to_file_path())
            && let Err(e) = open_with(&bundle, &path)
        {
            eprintln!(
                "{}",
                tf!(
                    "Falha ao abrir o arquivo: {e}",
                    "Failed to open the file: {e}"
                )
            );
        }
    });
    panel.beginWithCompletionHandler(&completion);
    Ok(())
}

pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    run(Command::new("/usr/bin/open")
        .args(["-b", "com.apple.Terminal"])
        .arg(dir))
    .map_err(|e| e.to_string())
}

/// Os argumentos nunca são interpolados no fonte AppleScript. A pasta é um argumento
/// literal do shell e o comando deve ser uma das ações de compilação do aplicativo.
pub fn run_in_terminal(dir: &Path, command: &str) -> Result<(), String> {
    if !crate::core::settings::TERMINAL_MENU
        .iter()
        .any(|(_, _, cmd)| *cmd == Some(command))
    {
        return Err(t!("Comando desconhecido.", "Unknown command.").to_owned());
    }
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    if dir.to_str().is_none_or(|s| s.contains(char::is_control)) {
        return Err(t!(
            "Nome de pasta incompatível com o Terminal.",
            "Folder name unsupported by Terminal."
        )
        .to_owned());
    }
    const SCRIPT: &str = r#"on run argv
        set folderPath to quoted form of (item 1 of argv)
        set task to item 2 of argv
        tell application id "com.apple.Terminal"
            activate
            do script ("cd -- " & folderPath & " && " & task)
        end tell
    end run"#;
    run(Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT])
        .arg(dir)
        .arg(command))
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_accepts_only_menu_actions_and_no_control_characters() {
        assert!(run_in_terminal(Path::new("/"), "cargo check; other").is_err());
        assert!(run_in_terminal(Path::new("/tmp/a\nb"), "cargo check").is_err());
    }
}
