//! Ações de arquivo, área de transferência, terminal e resultados dos diálogos nativos.
use eframe::egui;
use std::path::PathBuf;

use super::{GtApp, Request, ToastKind, Transfer};
use crate::app::file_operations::{CopyConflictMode, normalize_lexical};
use crate::fluent::{self, icon as I};
use crate::gui::desktop::{self, DialogOutcome, DialogPurpose};
use crate::gui::modals::Modal;

pub(super) struct Paste {
    source: desktop::ClipboardFiles,
    target: PathBuf,
    as_root: bool,
}

impl GtApp {
    pub fn copy_path_text(&mut self, ctx: &egui::Context, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        self.paste_request = Request::Idle;
        self.ctrl.state.clipboard_paths.clear();
        self.clipboard_cut = false;
        self.clipboard_on_system = false;
        ctx.copy_text(
            paths
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("\n"),
        );
        self.toast(
            t!("Caminho copiado como texto", "Path copied as text"),
            ToastKind::Info,
        );
    }

    pub fn copy_selection_to_clipboard(&mut self) {
        self.put_selection_on_clipboard(false);
    }

    pub fn cut_selection_to_clipboard(&mut self) {
        self.put_selection_on_clipboard(true);
    }

    fn put_selection_on_clipboard(&mut self, cut: bool) {
        let paths = self.selected_paths();
        self.put_paths_on_clipboard(paths, cut);
    }

    /// Copia/recorta caminhos quaisquer (lista de arquivos ou item do painel esquerdo).
    pub fn put_paths_on_clipboard(&mut self, paths: Vec<PathBuf>, cut: bool) {
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        self.paste_request = Request::Idle;
        let system = desktop::clipboard_copy_paths(&paths, cut);
        self.ctrl.state.clipboard_paths = paths;
        self.clipboard_cut = cut;
        self.clipboard_on_system = system;
        let verb = if cut {
            t!("recortado(s)", "cut")
        } else {
            t!("copiado(s)", "copied")
        };
        let hint = if !system {
            t!("somente no GT Files", "GT Files only")
        } else if cut {
            t!("cole para mover", "paste to move")
        } else {
            t!(
                "Cole aqui ou em outro programa compatível",
                "Paste here or in another compatible app"
            )
        };
        self.toast(
            tf!(
                "{n} item(ns) {verb} — {hint}",
                "{n} item(s) {verb} — {hint}"
            ),
            ToastKind::Info,
        );
    }

    /// Cola na pasta atual (ou em `into`, quando colado sobre uma pasta).
    /// Recortado aqui (Ctrl+X) ou no Dolphin/Nautilus → MOVE; copiado → COPIA.
    pub(in crate::gui) fn paste_into(
        &mut self,
        ctx: &egui::Context,
        into: Option<PathBuf>,
        as_root: bool,
    ) {
        if self.paste_request.pending() {
            return;
        }
        // A pasta é a do clique, mesmo se a resposta chegar após uma troca de aba.
        let target = into.unwrap_or_else(|| self.ctrl.state.active_tab().current_path.clone());
        let read = move || {
            Ok(Paste {
                source: desktop::clipboard_read_files(),
                target,
                as_root,
            })
        };
        // No macOS a marca do recorte local fica na thread da interface (thread_local).
        #[cfg(not(target_os = "macos"))]
        {
            self.paste_request = Request::start(ctx, read);
        }
        #[cfg(target_os = "macos")]
        {
            let _ = ctx;
            self.paste_request = Request::Done(read());
        }
        self.poll_paste();
    }

    pub(super) fn poll_paste(&mut self) {
        let Some(result) = self.paste_request.take_result() else {
            return;
        };
        let Paste {
            source,
            target,
            as_root,
        } = match result {
            Ok(paste) => paste,
            Err(message) => {
                self.toast(message, ToastKind::Error);
                return;
            }
        };
        let (paths, cut) = paste_source(
            source,
            &self.ctrl.state.clipboard_paths,
            self.clipboard_cut,
            self.clipboard_on_system,
        );
        if paths.is_empty() {
            self.toast(
                t!(
                    "A área de transferência não contém arquivos.",
                    "The clipboard does not contain files."
                ),
                ToastKind::Warning,
            );
            return;
        }
        let kind = if cut { Transfer::Move } else { Transfer::Copy };
        if cut {
            // Um recorte só pode ser colado uma vez.
            self.ctrl.state.clipboard_paths.clear();
            self.clipboard_cut = false;
        }
        self.transfer(paths, target, kind, as_root);
    }

    /// Copia (ou move) `paths` para `target`, perguntando o que fazer se houver nomes iguais.
    pub fn import_paths(&mut self, paths: Vec<PathBuf>, target: PathBuf, as_root: bool) {
        self.transfer(paths, target, Transfer::Copy, as_root);
    }

    pub fn transfer(
        &mut self,
        paths: Vec<PathBuf>,
        target: PathBuf,
        kind: Transfer,
        as_root: bool,
    ) {
        if paths.is_empty() {
            return;
        }
        let target = normalize_lexical(&target);
        // Mover para a mesma pasta não faz nada; mover uma pasta para dentro dela é bloqueado.
        if kind == Transfer::Move {
            if paths.iter().all(|p| p.parent() == Some(target.as_path())) {
                self.toast(
                    t!(
                        "Os itens já estão nesta pasta.",
                        "The items are already in this folder."
                    ),
                    ToastKind::Info,
                );
                return;
            }
            if let Some(p) = paths.iter().find(|p| target.starts_with(p)) {
                self.modal = Some(Modal::Message {
                    title: t!("Não é possível mover", "Cannot move").into(),
                    body: tf!(
                        "{} não pode ser movido para dentro dele mesmo.",
                        "{} cannot be moved into itself.",
                        p.display()
                    ),
                    error: true,
                });
                return;
            }
        }
        self.start_transfer(paths, target, kind, None, as_root);
    }

    pub fn start_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        target: PathBuf,
        kind: Transfer,
        mode: Option<CopyConflictMode>,
        as_root: bool,
    ) {
        let id = self
            .ctrl
            .request_transfer(paths, target, kind, mode, as_root);
        if id.is_some() {
            self.show_ops_panel();
        } else {
            self.toast(self.ctrl.state.status.clone(), ToastKind::Error);
        }
    }

    pub fn request_delete(&mut self, as_root: bool) {
        let paths = self.selected_paths();
        if !paths.is_empty() {
            self.modal = Some(Modal::ConfirmDelete {
                paths,
                as_root,
                undo_position: None,
            });
        }
    }

    /// Abre a pasta atual no terminal padrão do sistema.
    pub fn open_terminal_here(&mut self) {
        let dir = self.ctrl.state.active_tab().current_path.clone();
        self.open_terminal_at(&dir);
    }

    /// Abre o terminal em `dir` já executando `command`, com a saída ao vivo.
    pub fn run_in_terminal_at(&mut self, dir: &std::path::Path, command: &str) {
        if let Err(msg) = crate::platform::desktop::run_in_terminal(dir, command) {
            self.toast(&msg, ToastKind::Error);
        }
    }

    /// Itens de terminal dos menus de pasta: abrir o terminal em `dir` e, se a pasta for um
    /// projeto Rust (tem `Cargo.toml`), compilar nela com a saída visível no terminal.
    pub fn terminal_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        dir: &std::path::Path,
        shortcut: &str,
    ) {
        // Quais itens aparecem é escolha do usuário (Configurações → Menu das pastas: terminal).
        let is_cargo = match &self.cargo_dir_cache {
            Some((cached_dir, v)) if cached_dir == dir => *v,
            _ => {
                let v = dir.join("Cargo.toml").is_file();
                self.cargo_dir_cache = Some((dir.to_path_buf(), v));
                v
            }
        };
        for (key, label, command) in crate::core::settings::TERMINAL_MENU {
            let label = crate::core::settings::terminal_menu_label(key, label);
            if !self
                .ctrl
                .state
                .settings
                .terminal_menu
                .iter()
                .any(|k| k == key)
            {
                continue;
            }
            match command {
                None => {
                    if fluent::menu_item(ui, Some(I::TERMINAL_WINDOW), label, shortcut).clicked() {
                        self.open_terminal_at(dir);
                        ui.close();
                    }
                }
                Some(cmd) if is_cargo => {
                    if fluent::menu_item(
                        ui,
                        Some(I::TERMINAL_WINDOW),
                        &tf!("{label} (no terminal)", "{label} (in the terminal)"),
                        "",
                    )
                    .clicked()
                    {
                        self.run_in_terminal_at(dir, cmd);
                        ui.close();
                    }
                }
                Some(_) => {}
            }
        }
    }

    /// Abre `dir` no terminal padrão e avisa se nenhum terminal abriu.
    pub fn open_terminal_at(&mut self, dir: &std::path::Path) {
        if let Err(msg) = crate::platform::desktop::open_terminal(dir) {
            self.toast(&msg, ToastKind::Error);
        }
    }

    pub fn begin_rename_selected(&mut self) {
        if self.selected.len() == 1 {
            let idx = *self.selected.iter().next().unwrap();
            // O editor só existe na linha desenhada: rola até ela; item fora da lista filtrada não abre.
            let row = self.ctrl.state.visible.iter().position(|&v| v == idx);
            if let (Some(item), Some(row)) = (self.ctrl.state.all_items.get(idx), row) {
                self.rename = Some((idx, item.name.clone(), true));
                self.scroll_to_row = Some(row);
            }
        }
    }

    pub fn handle_dialog_outcomes(&mut self) {
        while let Some(outcome) = self.dialogs.poll() {
            match outcome {
                DialogOutcome::Cancelled => {}
                DialogOutcome::Picked(purpose, path) => self.apply_dialog(purpose, path),
                DialogOutcome::Unavailable(purpose, start) => {
                    self.modal = Some(Modal::PathInput {
                        purpose,
                        value: start.to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }

    pub fn apply_dialog(&mut self, purpose: DialogPurpose, path: PathBuf) {
        match purpose {
            DialogPurpose::DriveCredentials => self.drive.connect_file(path),
            DialogPurpose::DriveSource => self.drive.add_sources(vec![path]),
            DialogPurpose::DriveRestore(remote, item) => self.drive.restore(remote, item, path),
            DialogPurpose::CopyAsRootTo(paths) => self.import_paths(paths, path, true),
            DialogPurpose::CopyTo(paths) => self.import_paths(paths, path, false),
            DialogPurpose::MoveTo(paths) => self.transfer(paths, path, Transfer::Move, false),
            DialogPurpose::MoveAsRootTo(paths) => self.transfer(paths, path, Transfer::Move, true),
            DialogPurpose::ExportTree(dir) => self.ctrl.export_directory_tree_async(dir, path),
            DialogPurpose::ExportResults { include_lines } => {
                self.ctrl.export_search_results_async(path, include_lines);
            }
        }
    }
}

// Uma cópia posterior pode conter exatamente os mesmos caminhos de um recorte antigo.
fn paste_source(
    sys: desktop::ClipboardFiles,
    local: &[PathBuf],
    cut: bool,
    published: bool,
) -> (Vec<PathBuf>, bool) {
    if !sys.paths.is_empty() || (sys.readable && published) {
        (sys.paths, sys.cut)
    } else if published && cut {
        // Não mover com base num recorte antigo quando a leitura do sistema falhar.
        (Vec::new(), false)
    } else {
        (local.to_vec(), cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colagem_respeita_copia_externa_depois_de_recortar() {
        let paths = vec![PathBuf::from("/tmp/a b")];
        let sys = |paths, cut, readable| desktop::ClipboardFiles {
            paths,
            cut,
            readable,
        };
        assert_eq!(
            paste_source(sys(paths.clone(), false, true), &paths, true, true),
            (paths.clone(), false)
        );
        assert_eq!(
            paste_source(sys(paths.clone(), true, true), &paths, false, true),
            (paths.clone(), true)
        );
        assert_eq!(
            paste_source(sys(vec![], false, true), &paths, false, true),
            (vec![], false)
        );
        assert_eq!(
            paste_source(sys(vec![], false, false), &paths, true, true),
            (vec![], false)
        );
        assert_eq!(
            paste_source(sys(vec![], false, false), &paths, true, false),
            (paths.clone(), true)
        );
    }
}
