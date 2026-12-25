//! Menus de contexto dos itens selecionados e da área vazia da lista.
use eframe::egui;
use std::path::{Path, PathBuf};

use crate::app::archive::{ArchiveAction, CompressionOptions, SevenZipIntegration};
use crate::core::models::folder_display_name;
use crate::fluent::{self, icon as I};
use crate::gui::app::GtApp;
use crate::gui::controls::{menu_choice, menu_choice_if};
use crate::gui::desktop::DialogPurpose;
use crate::gui::modals::Modal;
use crate::gui::pages::Page;

/// Seleção sobre a qual o menu de contexto age.
struct Target {
    /// Primeiro item selecionado.
    path: Option<PathBuf>,
    is_dir: bool,
    any: bool,
    single: bool,
}

impl GtApp {
    pub(super) fn item_context_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(250.0);
        let first = self.selection().next();
        let target = Target {
            path: first.map(|i| i.full_path.clone()),
            is_dir: first.is_some_and(|i| i.is_directory),
            any: first.is_some(),
            single: first.is_some() && self.selected.len() == 1,
        };
        self.open_menu_items(ui, &target);
        fluent::divider(ui);
        self.transfer_menu_items(ui, &target);
        self.name_menu_items(ui, &target);
        fluent::divider(ui);
        self.tool_menu_items(ui, &target);
        fluent::divider(ui);
        if menu_choice_if(
            ui,
            target.any,
            Some(I::TRASH),
            t!("Excluir…", "Delete…"),
            "Delete",
        ) {
            self.request_delete(false);
        }
        if menu_choice(
            ui,
            Some(I::INFO),
            t!("Propriedades", "Properties"),
            "Alt+Enter",
        ) {
            let paths = self.selected_paths();
            self.open_properties(paths);
        }
    }

    fn open_menu_items(&mut self, ui: &mut egui::Ui, target: &Target) {
        let Some(path) = &target.path else {
            return;
        };
        let single = target.single;
        if menu_choice_if(
            ui,
            single,
            Some(I::ARROW_SQUARE_OUT),
            t!("Abrir", "Open"),
            "Enter",
        ) {
            self.open_path(path.clone(), target.is_dir);
        }
        if target.is_dir {
            let label = t!("Abrir em nova aba", "Open in new tab");
            if menu_choice_if(ui, single, Some(I::PLUS), label, "") {
                self.open_tab(path.clone());
            }
            return;
        }
        let label = t!("Abrir com…", "Open with…");
        if menu_choice_if(ui, single, Some(I::APP_WINDOW), label, "") {
            self.modal = Some(Modal::open_with(ui.ctx(), path.clone()));
        }
        let label = t!("Abrir local do arquivo", "Open file location");
        if menu_choice_if(ui, single, Some(I::FOLDER_OPEN), label, "")
            && let Some(parent) = path.parent()
        {
            self.navigate(parent.to_path_buf());
        }
    }

    /// Recortar, copiar, colar e mover.
    fn transfer_menu_items(&mut self, ui: &mut egui::Ui, target: &Target) {
        let any = target.any;
        if menu_choice_if(
            ui,
            any,
            Some(I::SCISSORS),
            t!("Recortar", "Cut"),
            shortcut!("X"),
        ) {
            self.cut_selection_to_clipboard();
        }
        if menu_choice_if(ui, any, Some(I::COPY), t!("Copiar", "Copy"), shortcut!("C")) {
            self.copy_selection_to_clipboard();
        }
        if menu_choice(
            ui,
            Some(I::CLIPBOARD),
            t!("Colar aqui", "Paste here"),
            shortcut!("V"),
        ) {
            self.paste_into(ui.ctx(), None, false);
        }
        if let Some(path) = target
            .path
            .as_ref()
            .filter(|_| target.single && target.is_dir)
            && menu_choice(
                ui,
                Some(I::CLIPBOARD),
                t!("Colar dentro desta pasta", "Paste into this folder"),
                "",
            )
        {
            self.paste_into(ui.ctx(), Some(path.clone()), false);
        }
        if menu_choice_if(
            ui,
            any,
            Some(I::FOLDER_OPEN),
            t!("Copiar para…", "Copy to…"),
            "",
        ) {
            self.pick_destination(
                ui.ctx(),
                t!(
                    "Copiar para — escolha a pasta de destino",
                    "Copy to — choose the destination folder"
                ),
                DialogPurpose::CopyTo,
            );
        }
        if menu_choice_if(
            ui,
            any,
            Some(I::ARROW_SQUARE_OUT),
            t!("Mover para…", "Move to…"),
            "",
        ) {
            self.pick_destination(
                ui.ctx(),
                t!(
                    "Mover para — escolha a pasta de destino",
                    "Move to — choose the destination folder"
                ),
                DialogPurpose::MoveTo,
            );
        }
    }

    /// Escolha da pasta de destino para os itens selecionados.
    fn pick_destination(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        purpose: fn(Vec<PathBuf>) -> DialogPurpose,
    ) {
        let paths = self.selected_paths();
        let start = self.ctrl.state.active_tab().current_path.clone();
        self.dialogs.pick_folder(ctx, title, &start, purpose(paths));
    }

    fn name_menu_items(&mut self, ui: &mut egui::Ui, target: &Target) {
        let label = t!("Renomear", "Rename");
        if menu_choice_if(ui, target.single, Some(I::PENCIL_SIMPLE), label, "F2") {
            self.begin_rename_selected();
        }
        if menu_choice_if(
            ui,
            target.any,
            Some(I::CLIPBOARD_TEXT),
            t!("Copiar caminho", "Copy path"),
            shortcut!("Shift+C"),
        ) {
            self.copy_path_text(ui.ctx(), &self.selected_paths());
        }
        // A ação alterna: o rótulo diz o que vai acontecer com esta pasta.
        let is_favorite = target
            .path
            .as_ref()
            .is_some_and(|i| self.ctrl.state.favorites.iter().any(|f| f.path == *i));
        let label = if is_favorite {
            t!("Remover dos favoritos", "Remove from favorites")
        } else {
            t!("Favoritar pasta", "Add folder to favorites")
        };
        if menu_choice_if(ui, target.single && target.is_dir, Some(I::STAR), label, "")
            && let Some(path) = &target.path
        {
            self.ctrl.toggle_favorite_path(path);
        }
    }

    /// Backup, 7-Zip, administrador, terminal e lista de arquivos.
    fn tool_menu_items(&mut self, ui: &mut egui::Ui, target: &Target) {
        if menu_choice_if(
            ui,
            target.any && !self.drive.busy(),
            Some(I::UPLOAD_SIMPLE),
            t!("Backup no Google Drive…", "Back up to Google Drive…"),
            "",
        ) {
            self.drive.select(self.selected_paths());
            self.page = Page::Drive;
        }
        ui.menu_button("7-Zip", |ui| self.archive_menu(ui, target));
        if !cfg!(target_os = "macos") {
            self.administrator_menu(ui, target.any);
        }
        if let Some(path) = target
            .path
            .as_ref()
            .filter(|_| target.single && target.is_dir)
        {
            self.terminal_menu_items(ui, path, "");
            if menu_choice(
                ui,
                Some(I::EXPORT),
                t!(
                    "Salvar lista de pastas e arquivos…",
                    "Save list of folders and files…"
                ),
                "",
            ) {
                let suggested = self.ctrl.state.active_tab().current_path.join(tf!(
                    "Lista_{}.txt",
                    "List_{}.txt",
                    folder_display_name(path)
                ));
                self.save_folder_list(ui.ctx(), &suggested, path.clone());
            }
        }
    }

    fn save_folder_list(&mut self, ctx: &egui::Context, suggested: &Path, dir: PathBuf) {
        self.dialogs.save_file(
            ctx,
            t!(
                "Salvar lista de pastas e arquivos",
                "Save list of folders and files"
            ),
            suggested,
            DialogPurpose::ExportTree(dir),
        );
    }

    fn archive_menu(&mut self, ui: &mut egui::Ui, target: &Target) {
        let archive = target.path.as_ref().filter(|path| {
            target.single && !target.is_dir && SevenZipIntegration::is_archive(path)
        });
        let extract = [
            (
                t!("Extrair aqui", "Extract here"),
                ArchiveAction::ExtractHere,
            ),
            (
                t!(
                    "Extrair para pasta com o nome do arquivo",
                    "Extract to a folder named after the file"
                ),
                ArchiveAction::ExtractToFolder,
            ),
        ];
        for (label, action) in extract {
            if menu_choice_if(ui, archive.is_some(), None, label, "")
                && let Some(path) = archive
            {
                self.ctrl
                    .start_archive(action, vec![path.clone()], CompressionOptions::default());
                self.show_ops_panel();
            }
        }
        if menu_choice_if(ui, target.any, None, t!("Compactar…", "Compress…"), "") {
            let paths = self.selected_paths();
            self.modal = Some(Modal::compress(paths));
        }
    }

    fn administrator_menu(&mut self, ui: &mut egui::Ui, has_selection: bool) {
        ui.menu_button(t!("Como administrador", "As administrator"), |ui| {
            let elev = crate::platform::elevation::elevation_label();
            if menu_choice_if(
                ui,
                has_selection,
                None,
                &tf!("Copiar para… ({elev})", "Copy to… ({elev})"),
                "",
            ) {
                let paths = self.selected_paths();
                let start = self.ctrl.state.active_tab().current_path.clone();
                self.dialogs.pick_folder(
                    ui.ctx(),
                    t!(
                        "Copiar como administrador — destino",
                        "Copy as administrator — destination"
                    ),
                    &start,
                    DialogPurpose::CopyAsRootTo(paths),
                );
            }
            if menu_choice_if(
                ui,
                has_selection,
                None,
                &tf!("Mover para… ({elev})", "Move to… ({elev})"),
                "",
            ) {
                let paths = self.selected_paths();
                let start = self.ctrl.state.active_tab().current_path.clone();
                self.dialogs.pick_folder(
                    ui.ctx(),
                    t!(
                        "Mover como administrador — destino",
                        "Move as administrator — destination"
                    ),
                    &start,
                    DialogPurpose::MoveAsRootTo(paths),
                );
            }
            if menu_choice(
                ui,
                None,
                &tf!(
                    "Colar aqui ({elev}) — copia, ou move se recortado",
                    "Paste here ({elev}) — copies, or moves if cut"
                ),
                "",
            ) {
                self.paste_into(ui.ctx(), None, true);
            }
            if menu_choice_if(
                ui,
                has_selection,
                None,
                &tf!("Excluir… ({elev})", "Delete… ({elev})"),
                "",
            ) {
                self.request_delete(true);
            }
        });
    }

    pub(super) fn background_context_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(240.0);
        if menu_choice(ui, Some(I::FOLDER_PLUS), t!("Nova pasta", "New folder"), "") {
            self.modal = Some(Modal::new_folder());
        }
        if menu_choice(
            ui,
            Some(I::FILE_PLUS),
            t!("Novo arquivo vazio", "New empty file"),
            "",
        ) {
            self.modal = Some(Modal::new_file());
        }
        if menu_choice(ui, Some(I::CLIPBOARD), t!("Colar", "Paste"), "") {
            self.paste_into(ui.ctx(), None, false);
        }
        if !cfg!(target_os = "macos")
            && menu_choice(
                ui,
                Some(I::SHIELD_CHECK),
                &tf!(
                    "Colar como administrador ({})",
                    "Paste as administrator ({})",
                    crate::platform::elevation::elevation_label()
                ),
                "",
            )
        {
            self.paste_into(ui.ctx(), None, true);
        }
        fluent::divider(ui);
        if menu_choice(ui, Some(I::ARROW_CLOCKWISE), t!("Atualizar", "Refresh"), "") {
            self.ctrl.reload();
        }
        let hidden = self.ctrl.state.show_hidden;
        if menu_choice(
            ui,
            Some(if hidden { I::EYE_SLASH } else { I::EYE }),
            &tf!(
                "{} ocultos",
                "{} hidden files",
                if hidden {
                    t!("Esconder", "Hide")
                } else {
                    t!("Mostrar", "Show")
                }
            ),
            "",
        ) {
            self.set_show_hidden(!hidden);
        }
        let here = self.ctrl.state.active_tab().current_path.clone();
        self.terminal_menu_items(ui, &here, "Shift+F4");
        if menu_choice(
            ui,
            Some(I::EXPORT),
            t!(
                "Salvar lista desta pasta e subpastas…",
                "Save list of this folder and subfolders…"
            ),
            "",
        ) {
            let suggested = here.join(t!("Lista_de_pastas.txt", "Folder_list.txt"));
            self.save_folder_list(ui.ctx(), &suggested, here);
        }
        fluent::divider(ui);
        if menu_choice(
            ui,
            Some(I::INFO),
            t!("Propriedades da pasta", "Folder properties"),
            "",
        ) {
            self.open_properties(Vec::new());
        }
    }
}
