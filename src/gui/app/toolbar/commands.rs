//! Catálogo comum aos botões e às preferências. A configuração guarda as chaves,
//! nunca os rótulos traduzidos nem a posição na lista.
use kit_rune::prelude::*;
use kit_rune::rune::Icon;

use crate::app::archive::{ArchiveAction, SevenZipIntegration};
use crate::core::settings::ExplorerSettings;
use crate::gui::app::GtApp;
use crate::gui::icons;
use crate::gui::modals::PromptKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewFolder,
    NewFile,
    Cut,
    Copy,
    Paste,
    CopyPath,
    Rename,
    Duplicate,
    Delete,
    Undo,
    SelectAll,
    Compress,
    ExtractFolder,
    ExtractHere,
    Properties,
    Permissions,
    Hidden,
    Details,
    Operations,
    History,
}

use Action::*;

impl Action {
    pub const GROUPS: [&'static [Self]; 4] = [
        &[NewFolder, NewFile],
        &[
            Cut, Copy, Paste, CopyPath, Rename, Duplicate, Delete, Undo, SelectAll,
        ],
        &[
            Compress,
            ExtractFolder,
            ExtractHere,
            Properties,
            Permissions,
        ],
        &[Hidden, Details, Operations, History],
    ];

    pub fn info(self) -> (&'static str, &'static Icon, &'static str) {
        match self {
            NewFolder => (
                "new-folder",
                &icons::FOLDER_PLUS,
                t!("Nova pasta", "New folder"),
            ),
            NewFile => (
                "new-file",
                &icons::FILE_PLUS,
                t!("Novo arquivo", "New file"),
            ),
            Cut => ("cut", &icons::SCISSORS, t!("Recortar", "Cut")),
            Copy => ("copy", &icon::COPY, t!("Copiar", "Copy")),
            Paste => ("paste", &icon::CLIPBOARD, t!("Colar", "Paste")),
            CopyPath => (
                "copy-path",
                &icons::CLIPBOARD_TEXT,
                t!("Copiar caminho", "Copy path"),
            ),
            Rename => (
                "rename-command",
                &icon::PENCIL_SIMPLE,
                t!("Renomear", "Rename"),
            ),
            Duplicate => ("duplicate", &icons::DUPLICATE, t!("Duplicar", "Duplicate")),
            Delete => ("delete", &icon::TRASH, t!("Excluir", "Delete")),
            Undo => ("undo", &icon::ARROW_LEFT, t!("Desfazer", "Undo")),
            SelectAll => (
                "select-all",
                &icon::CHECK,
                t!("Selecionar tudo", "Select all"),
            ),
            Compress => ("compress", &icons::ARCHIVE, t!("Compactar", "Compress")),
            ExtractFolder => (
                "extract-folder",
                &icons::PACKAGE,
                t!("Extrair para pasta", "Extract to folder"),
            ),
            ExtractHere => (
                "extract-here",
                &icon::ARROW_DOWN,
                t!("Extrair aqui", "Extract here"),
            ),
            Properties => ("properties", &icon::INFO, t!("Propriedades", "Properties")),
            Permissions => ("permissions", &icon::LOCK, t!("Permissões", "Permissions")),
            Hidden => (
                "show-hidden",
                &icon::EYE,
                t!("Mostrar ocultos", "Show hidden files"),
            ),
            Details => (
                "details-toggle",
                &icons::SIDEBAR_SIMPLE,
                t!("Detalhes", "Details"),
            ),
            Operations => (
                "operations-toggle",
                &icons::STACK,
                t!("Painel de operações", "Operations panel"),
            ),
            History => ("open-history", &icon::CLOCK, t!("Histórico", "History")),
        }
    }

    fn standard(self) -> bool {
        !matches!(
            self,
            NewFile | Duplicate | Undo | SelectAll | ExtractHere | History
        )
    }

    pub fn shown(self, settings: &ExplorerSettings) -> bool {
        settings.toolbar_commands.as_ref().map_or_else(
            || self.standard(),
            |keys| keys.iter().any(|k| k == self.info().0),
        )
    }

    /// A ordem é independente da visibilidade. Perfis antigos mantêm os grupos
    /// originais. Chaves desconhecidas ou repetidas não criam botões extras.
    fn ordered(settings: &ExplorerSettings) -> Vec<Self> {
        let mut actions: Vec<_> = Self::GROUPS.into_iter().flatten().copied().collect();
        if !settings.toolbar_order.is_empty() {
            actions.sort_by_cached_key(|action| {
                let key = action.info().0;
                settings
                    .toolbar_order
                    .iter()
                    .position(|k| k == key)
                    .unwrap_or(usize::MAX)
            });
        }
        actions
    }

    pub fn visible(settings: &ExplorerSettings) -> Vec<Self> {
        let mut actions = Self::ordered(settings);
        actions.retain(|a| a.shown(settings));
        actions
    }

    /// Move entre os visíveis sem perder os lugares dos comandos ocultos.
    pub fn move_to(self, settings: &mut ExplorerSettings, target: usize) {
        let mut all = Self::ordered(settings);
        let slots: Vec<_> = all
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.shown(settings).then_some(i))
            .collect();
        let Some(from) = slots.iter().position(|&i| all[i] == self) else {
            return;
        };
        if target >= slots.len() || from == target {
            return;
        }
        if target < from {
            for i in (target..from).rev() {
                all.swap(slots[i], slots[i + 1]);
            }
        } else {
            for i in from..target {
                all.swap(slots[i], slots[i + 1]);
            }
        }
        settings.toolbar_order = all.into_iter().map(|a| a.info().0.to_owned()).collect();
    }

    pub fn toggle(self, settings: &mut ExplorerSettings) {
        let keys = settings.toolbar_commands.get_or_insert_with(|| {
            Self::GROUPS
                .into_iter()
                .flatten()
                .filter(|a| a.standard())
                .map(|a| a.info().0.to_owned())
                .collect()
        });
        let key = self.info().0;
        if keys.iter().any(|k| k == key) {
            keys.retain(|k| k != key);
        } else {
            keys.push(key.to_owned());
        }
    }

    pub(super) fn disabled(self, app: &GtApp) -> bool {
        let single = app.selection().next().filter(|_| app.selected.len() == 1);
        match self {
            Cut | Copy | CopyPath | Delete | Compress | Duplicate => app.selected.is_empty(),
            SelectAll => app.ctrl.state.visible.is_empty(),
            Rename => single.is_none(),
            Permissions => single.is_some_and(|i| i.is_symlink),
            ExtractFolder | ExtractHere => !single.is_some_and(|i| {
                !i.is_directory && !i.is_symlink && SevenZipIntegration::is_archive(&i.full_path)
            }),
            _ => false,
        }
    }

    pub(super) fn hint(self, app: &GtApp) -> String {
        match self {
            NewFolder => shortcut!("Nova pasta", "New folder", "Shift+N"),
            Cut => shortcut!("Recortar", "Cut", "X"),
            Copy => shortcut!("Copiar", "Copy", "C"),
            Paste => shortcut!("Colar", "Paste", "V"),
            CopyPath => shortcut!(
                "Copiar caminho completo com nome e extensão",
                "Copy full path with name and extension",
                "Shift+C"
            ),
            Rename => t!("Renomear (F2)", "Rename (F2)"),
            Delete => t!("Excluir (Delete)", "Delete (Delete)"),
            Undo => shortcut!("Desfazer", "Undo", "Z"),
            SelectAll => shortcut!("Selecionar tudo", "Select all", "A"),
            ExtractFolder if !self.disabled(app) => {
                if let Some(item) = app.selection().next() {
                    return tf!(
                        "Extrair para a pasta “{}”",
                        "Extract to folder “{}”",
                        SevenZipIntegration::archive_folder_name(&item.full_path)
                    );
                }
                self.info().2
            }
            ExtractFolder => t!(
                "Selecione um arquivo compactado para extraí-lo em uma pasta com o mesmo nome",
                "Select an archive to extract it to a folder with the same name"
            ),
            Properties => t!("Propriedades (Alt+Enter)", "Properties (Alt+Enter)"),
            Permissions if app.selected.is_empty() => {
                t!("Permissões da pasta atual", "Current folder permissions")
            }
            Permissions => t!("Permissões da seleção", "Selection permissions"),
            Hidden => shortcut!("Mostrar ocultos", "Show hidden files", "H"),
            History => shortcut!("Histórico de operações", "Operation history", "Shift+H"),
            _ => self.info().2,
        }
        .into()
    }

    pub(super) fn run(self, app: &mut GtApp, tx: &mut Tx) {
        if self.disabled(app) {
            return;
        }
        match self {
            NewFolder => app.open_prompt(PromptKind::NewFolder),
            NewFile => app.open_prompt(PromptKind::NewFile),
            Cut => app.cut_selection_to_clipboard(),
            Copy => app.copy_selection_to_clipboard(),
            Paste => app.paste_into(None, false),
            CopyPath => app.copy_selected_paths(tx),
            Rename => app.begin_rename_selected(),
            Duplicate => app.duplicate(app.selected_paths()),
            Delete => app.request_delete(false),
            Undo => app.undo_last(),
            SelectAll => app.select_all(),
            Compress => app.compress_dialog(app.selected_paths()),
            ExtractFolder | ExtractHere => {
                let action = if self == ExtractFolder {
                    ArchiveAction::ExtractToFolder
                } else {
                    ArchiveAction::ExtractHere
                };
                if let Some(path) = app.selected_paths().pop() {
                    app.extract_archive(path, action);
                }
            }
            Properties => app.open_properties(app.selected_paths()),
            Permissions => app.open_permissions(app.selected_paths()),
            Hidden => app.set_show_hidden(!app.ctrl.visible_hidden()),
            Details => app.set_pref(|p| p.show_details_panel = !p.show_details_panel),
            Operations => {
                app.ops_open = !app.ops_open;
                app.ops_auto_close = None;
            }
            History => app.open_history(),
        }
    }
}
