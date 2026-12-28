//! Itens do menu dos itens selecionados e da área vazia da lista.
use std::path::{Path, PathBuf};

use kit_rune::prelude::*;
use kit_rune::rune_kit::MenuEntry;

use super::entry;
use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::core::models::folder_display_name;
use crate::gui::app::GtApp;
use crate::gui::desktop::DialogPurpose;
use crate::gui::icons;
use crate::gui::modals::PromptKind;

/// Seleção sobre a qual o menu age.
struct Target {
    /// Primeiro item selecionado.
    path: Option<PathBuf>,
    is_dir: bool,
    any: bool,
    single: bool,
}

impl Target {
    /// A pasta selecionada, se a seleção for só ela.
    fn folder(&self) -> Option<&PathBuf> {
        self.path.as_ref().filter(|_| self.single && self.is_dir)
    }
}

impl GtApp {
    pub(super) fn item_entries(&self) -> Vec<MenuEntry> {
        let first = self.selection().next();
        let target = Target {
            path: first.map(|i| i.full_path.clone()),
            is_dir: first.is_some_and(|i| i.is_directory),
            any: first.is_some(),
            single: first.is_some() && self.selected.len() == 1,
        };
        let mut entries = open_entries(&target);
        entries.push(MenuEntry::Separator);
        entries.extend(transfer_entries(&target));
        entries.extend(self.name_entries(&target));
        entries.push(MenuEntry::Separator);
        entries.extend(self.tool_entries(&target));
        entries.extend([
            MenuEntry::Separator,
            entry(
                Some(&icon::TRASH),
                t!("Excluir…", "Delete…"),
                "Delete",
                target.any,
                |s, _| s.request_delete(false),
            ),
            entry(
                Some(&icon::LOCK),
                t!("Permissões…", "Permissions…"),
                "",
                target.any && (!target.single || !first.is_some_and(|item| item.is_symlink)),
                |s, _| s.open_permissions(s.selected_paths()),
            ),
            entry(
                Some(&icon::INFO),
                t!("Propriedades", "Properties"),
                "Alt+Enter",
                true,
                |s, _| s.open_properties(s.selected_paths()),
            ),
        ]);
        entries
    }

    /// Escolha da pasta de destino para os itens selecionados.
    fn pick_destination(&mut self, title: &str, purpose: fn(Vec<PathBuf>) -> DialogPurpose) {
        let paths = self.selected_paths();
        let start = self.ctrl.state.active_tab().current_path.clone();
        self.dialogs
            .pick_folder(&self.waker, title, &start, purpose(paths));
    }

    fn name_entries(&self, target: &Target) -> Vec<MenuEntry> {
        // A ação alterna: o rótulo diz o que vai acontecer com esta pasta.
        let is_favorite = target
            .path
            .as_ref()
            .is_some_and(|i| self.ctrl.state.favorites.iter().any(|f| f.path == *i));
        let favorite = if is_favorite {
            t!("Remover dos favoritos", "Remove from favorites")
        } else {
            t!("Favoritar pasta", "Add folder to favorites")
        };
        let folder = target.folder().cloned();
        vec![
            entry(
                Some(&icon::PENCIL_SIMPLE),
                t!("Renomear", "Rename"),
                "F2",
                target.single,
                |s, _| s.begin_rename_selected(),
            ),
            entry(
                Some(&icons::CLIPBOARD_TEXT),
                t!("Copiar caminho", "Copy path"),
                shortcut!("Shift+C"),
                target.any,
                |s, tx| s.copy_path_text(tx, &s.selected_paths()),
            ),
            entry(
                Some(&icon::STAR),
                favorite,
                "",
                folder.is_some(),
                move |s, _| {
                    if let Some(folder) = &folder {
                        s.ctrl.toggle_favorite_path(folder);
                    }
                },
            ),
        ]
    }

    /// 7-Zip, administrador, terminal e lista de arquivos.
    fn tool_entries(&self, target: &Target) -> Vec<MenuEntry> {
        let mut entries = vec![
            self.submenu(
                "7zip",
                Some(&icons::ARCHIVE),
                "7-Zip",
                archive_entries(target),
            ),
            self.submenu(
                "admin",
                Some(&icons::SHIELD_CHECK),
                t!("Como administrador", "As administrator"),
                administrator_entries(target.any),
            ),
        ];
        if let Some(path) = target.folder() {
            entries.extend(self.terminal_entries(path, ""));
            let name = tf!("Lista_{}.txt", "List_{}.txt", folder_display_name(path));
            entries.push(self.folder_list_entry(
                t!(
                    "Salvar lista de pastas e arquivos…",
                    "Save list of folders and files…"
                ),
                name,
                path,
            ));
        }
        entries
    }

    fn folder_list_entry(&self, label: &str, name: String, dir: &Path) -> MenuEntry {
        let suggested = self.ctrl.state.active_tab().current_path.join(name);
        let dir = dir.to_path_buf();
        entry(Some(&icon::EXPORT), label, "", true, move |s, _| {
            s.dialogs.save_file(
                &s.waker,
                t!(
                    "Salvar lista de pastas e arquivos",
                    "Save list of folders and files"
                ),
                &suggested,
                DialogPurpose::ExportTree(dir.clone()),
            );
        })
    }

    pub(super) fn folder_entries(&self) -> Vec<MenuEntry> {
        let hidden = self.ctrl.state.show_hidden;
        let here = self.ctrl.state.active_tab().current_path.clone();
        let mut entries = vec![
            entry(
                Some(&icons::FOLDER_PLUS),
                t!("Nova pasta", "New folder"),
                shortcut!("Shift+N"),
                true,
                |s, _| s.open_prompt(PromptKind::NewFolder),
            ),
            entry(
                Some(&icons::FILE_PLUS),
                t!("Novo arquivo vazio", "New empty file"),
                "",
                true,
                |s, _| s.open_prompt(PromptKind::NewFile),
            ),
            entry(
                Some(&icon::CLIPBOARD),
                t!("Colar", "Paste"),
                shortcut!("V"),
                true,
                |s, _| s.paste_into(None, false),
            ),
            entry(
                Some(&icons::SHIELD_CHECK),
                tf!(
                    "Colar como administrador ({})",
                    "Paste as administrator ({})",
                    crate::platform::elevation::elevation_label()
                ),
                "",
                true,
                |s, _| s.paste_into(None, true),
            ),
            MenuEntry::Separator,
            entry(
                Some(&icons::ARROW_CLOCKWISE),
                t!("Atualizar", "Refresh"),
                "F5",
                true,
                |s, _| s.reload_keep_selection(),
            ),
            entry(
                Some(if hidden { &icon::EYE_SLASH } else { &icon::EYE }),
                if hidden {
                    t!("Esconder ocultos", "Hide hidden files")
                } else {
                    t!("Mostrar ocultos", "Show hidden files")
                },
                shortcut!("H"),
                true,
                move |s, _| s.set_show_hidden(!hidden),
            ),
        ];
        entries.extend(self.terminal_entries(&here, "Shift+F4"));
        entries.extend([
            self.folder_list_entry(
                t!(
                    "Salvar lista desta pasta e subpastas…",
                    "Save list of this folder and subfolders…"
                ),
                t!("Lista_de_pastas.txt", "Folder_list.txt").into(),
                &here,
            ),
            MenuEntry::Separator,
            entry(
                Some(&icon::LOCK),
                t!("Permissões da pasta…", "Folder permissions…"),
                "",
                true,
                |s, _| s.open_permissions(Vec::new()),
            ),
            entry(
                Some(&icon::INFO),
                t!("Propriedades da pasta", "Folder properties"),
                "",
                true,
                |s, _| s.open_properties(Vec::new()),
            ),
        ]);
        entries
    }
}

fn open_entries(target: &Target) -> Vec<MenuEntry> {
    let Some(path) = target.path.clone() else {
        return Vec::new();
    };
    let (open, is_dir) = (path.clone(), target.is_dir);
    let mut entries = vec![entry(
        Some(&icons::ARROW_SQUARE_OUT),
        t!("Abrir", "Open"),
        "Enter",
        target.single,
        move |s, _| s.open_path(open.clone(), is_dir),
    )];
    if is_dir {
        entries.push(entry(
            Some(&icon::PLUS),
            t!("Abrir em nova aba", "Open in new tab"),
            "",
            target.single,
            move |s, _| s.open_tab(path.clone()),
        ));
        return entries;
    }
    let parent = path.parent().map(Path::to_path_buf);
    entries.push(entry(
        Some(&icon::APP_WINDOW),
        t!("Abrir com…", "Open with…"),
        "",
        target.single,
        move |s, _| s.open_with_dialog(path.clone()),
    ));
    entries.push(entry(
        Some(&icon::FOLDER_OPEN),
        t!("Abrir local do arquivo", "Open file location"),
        "",
        target.single,
        move |s, _| {
            if let Some(parent) = &parent {
                s.navigate(parent.clone());
            }
        },
    ));
    entries
}

/// Recortar, copiar, duplicar, colar e mover.
fn transfer_entries(target: &Target) -> Vec<MenuEntry> {
    let any = target.any;
    let mut entries = vec![
        entry(
            Some(&icons::SCISSORS),
            t!("Recortar", "Cut"),
            shortcut!("X"),
            any,
            |s, _| s.cut_selection_to_clipboard(),
        ),
        entry(
            Some(&icon::COPY),
            t!("Copiar", "Copy"),
            shortcut!("C"),
            any,
            |s, _| s.copy_selection_to_clipboard(),
        ),
        entry(
            Some(&icons::DUPLICATE),
            t!("Duplicar", "Duplicate"),
            "",
            any,
            |s, _| s.duplicate(s.selected_paths()),
        ),
        entry(
            Some(&icon::CLIPBOARD),
            t!("Colar aqui", "Paste here"),
            shortcut!("V"),
            true,
            |s, _| s.paste_into(None, false),
        ),
    ];
    if let Some(folder) = target.folder().cloned() {
        entries.push(entry(
            Some(&icon::CLIPBOARD),
            t!("Colar dentro desta pasta", "Paste into this folder"),
            "",
            true,
            move |s, _| s.paste_into(Some(folder.clone()), false),
        ));
    }
    entries.extend([
        entry(
            Some(&icon::FOLDER_OPEN),
            t!("Copiar para…", "Copy to…"),
            "",
            any,
            |s, _| {
                s.pick_destination(
                    t!(
                        "Copiar para — escolha a pasta de destino",
                        "Copy to — choose the destination folder"
                    ),
                    DialogPurpose::CopyTo,
                )
            },
        ),
        entry(
            Some(&icons::ARROW_SQUARE_OUT),
            t!("Mover para…", "Move to…"),
            "",
            any,
            |s, _| {
                s.pick_destination(
                    t!(
                        "Mover para — escolha a pasta de destino",
                        "Move to — choose the destination folder"
                    ),
                    DialogPurpose::MoveTo,
                )
            },
        ),
    ]);
    entries
}

fn archive_entries(target: &Target) -> Vec<MenuEntry> {
    let archive = target
        .path
        .as_ref()
        .filter(|path| target.single && !target.is_dir && SevenZipIntegration::is_archive(path));
    let extract = |label: &str, action: ArchiveAction| {
        let path = archive.cloned();
        entry(None, label, "", path.is_some(), move |s, _| {
            if let Some(path) = &path {
                s.ctrl
                    .start_archive(action, vec![path.clone()], CompressionOptions::default());
                s.show_ops_panel();
            }
        })
    };
    vec![
        extract(
            t!("Extrair aqui", "Extract here"),
            ArchiveAction::ExtractHere,
        ),
        extract(
            t!(
                "Extrair para pasta com o nome do arquivo",
                "Extract to a folder named after the file"
            ),
            ArchiveAction::ExtractToFolder,
        ),
        entry(
            None,
            t!("Compactar…", "Compress…"),
            "",
            target.any,
            |s, _| s.compress_dialog(s.selected_paths()),
        ),
    ]
}

fn administrator_entries(any: bool) -> Vec<MenuEntry> {
    let elev = crate::platform::elevation::elevation_label();
    vec![
        entry(
            None,
            tf!("Copiar para… ({elev})", "Copy to… ({elev})"),
            "",
            any,
            |s, _| {
                s.pick_destination(
                    t!(
                        "Copiar como administrador — destino",
                        "Copy as administrator — destination"
                    ),
                    DialogPurpose::CopyAsRootTo,
                )
            },
        ),
        entry(
            None,
            tf!("Mover para… ({elev})", "Move to… ({elev})"),
            "",
            any,
            |s, _| {
                s.pick_destination(
                    t!(
                        "Mover como administrador — destino",
                        "Move as administrator — destination"
                    ),
                    DialogPurpose::MoveAsRootTo,
                )
            },
        ),
        entry(
            None,
            tf!(
                "Colar aqui ({elev}) — copia, ou move se recortado",
                "Paste here ({elev}) — copies, or moves if cut"
            ),
            "",
            true,
            |s, _| s.paste_into(None, true),
        ),
        entry(
            None,
            tf!("Excluir… ({elev})", "Delete… ({elev})"),
            "",
            any,
            |s, _| s.request_delete(true),
        ),
    ]
}
