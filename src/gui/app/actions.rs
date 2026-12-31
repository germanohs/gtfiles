//! Ações de arquivo, área de transferência, terminal e resultados dos diálogos nativos.
use std::path::PathBuf;

use kit_rune::prelude::{TextEdit, Tx};
use rayon::prelude::*;

use super::{GtApp, Request, ToastKind, Transfer};
use crate::app::archive::{ArchiveAction, CompressionOptions};
use crate::app::file_operations::CopyConflictMode;
use crate::core::paths::normalize_lexical;
use crate::gui::desktop::{self, DialogOutcome, DialogPurpose};
use crate::gui::modals::Modal;

pub(super) struct Paste {
    source: desktop::ClipboardFiles,
    target: PathBuf,
    as_root: bool,
}

impl GtApp {
    pub(in crate::gui) fn extract_archive(&mut self, path: PathBuf, action: ArchiveAction) {
        if self
            .ctrl
            .start_archive(action, vec![path], CompressionOptions::default())
            .is_some()
        {
            self.show_ops_panel();
        } else {
            self.toast(self.ctrl.state.status.clone(), ToastKind::Error);
        }
    }

    /// Uma nova cópia de texto também invalida uma leitura ou um recorte anterior.
    pub(in crate::gui) fn copy_text(&mut self, tx: &mut Tx, text: String) {
        self.path_text_request = Request::Idle;
        self.paste_request = Request::Idle;
        self.ctrl.state.clipboard_paths.clear();
        self.clipboard_cut = false;
        self.clipboard_on_system = false;
        tx.copy(text);
    }

    pub fn copy_path_text(&mut self, tx: &mut Tx, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let lines: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
        self.publish_paths(tx, lines.join("\n"), paths.len());
    }

    /// Com vários itens, conserva a ordem visível. Em listas extensas os índices
    /// e os itens do clique permanecem válidos mesmo se a pessoa trocar de aba.
    pub(in crate::gui) fn copy_selected_paths(&mut self, tx: &mut Tx) {
        let count = self.selected.len();
        if count < 2 {
            self.copy_path_text(tx, &self.selected_paths());
            return;
        }
        let state = &self.ctrl.state;
        let visible = state.visible.clone();
        let items = state.all_items.clone();
        let subset = (count != visible.len()).then(|| self.selected.clone());
        let prepare = move || {
            let chunk = |indices: &[usize]| {
                let mut lines = String::new();
                for &index in indices {
                    if subset.as_ref().is_none_or(|s| s.contains(&index))
                        && let Some(item) = items.get(index)
                    {
                        lines.push_str(&item.full_path.to_string_lossy());
                        lines.push('\n');
                    }
                }
                lines
            };
            let mut lines = if visible.len() < 1024 {
                chunk(&visible)
            } else {
                visible
                    .par_chunks(visible.len().div_ceil(8).max(256))
                    .map(chunk)
                    .collect::<Vec<_>>()
                    .concat()
            };
            lines.pop();
            (lines, count)
        };
        if state.visible.len() < 1024 {
            let (lines, count) = prepare();
            self.publish_paths(tx, lines, count);
        } else {
            self.paste_request = Request::Idle;
            self.path_text_request = Request::start(&self.waker, move || Ok(prepare()));
        }
    }

    pub(super) fn poll_path_text(&mut self, tx: &mut Tx) -> bool {
        let Some(result) = self.path_text_request.take_result() else {
            return false;
        };
        match result {
            Ok((text, count)) => self.publish_paths(tx, text, count),
            Err(message) => self.toast(message, ToastKind::Error),
        }
        true
    }

    fn publish_paths(&mut self, tx: &mut Tx, lines: String, count: usize) {
        self.copy_text(tx, lines);
        let notice = if count == 1 {
            t!("Caminho copiado como texto", "Path copied as text").into()
        } else {
            tf!(
                "{} caminhos copiados, um por linha.",
                "{} paths copied, one per line.",
                crate::core::models::format_integer(count as u64)
            )
        };
        self.toast(notice, ToastKind::Info);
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
        self.path_text_request = Request::Idle;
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
    pub(in crate::gui) fn paste_into(&mut self, into: Option<PathBuf>, as_root: bool) {
        if self.paste_request.pending() || self.path_text_request.pending() {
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
        self.paste_request = Request::start(&self.waker, read);
        self.poll_paste();
    }

    /// Aplica a leitura da área de transferência. Devolve `true` se ela chegou agora.
    pub(super) fn poll_paste(&mut self) -> bool {
        let Some(result) = self.paste_request.take_result() else {
            return false;
        };
        let Paste {
            source,
            target,
            as_root,
        } = match result {
            Ok(paste) => paste,
            Err(message) => {
                self.toast(message, ToastKind::Error);
                return true;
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
            return true;
        }
        let kind = if cut { Transfer::Move } else { Transfer::Copy };
        if cut {
            // Um recorte só pode ser colado uma vez.
            self.ctrl.state.clipboard_paths.clear();
            self.clipboard_cut = false;
        }
        self.transfer(paths, target, kind, as_root);
        true
    }

    /// Copia (ou move) `paths` para `target`, perguntando o que fazer se houver nomes iguais.
    pub fn import_paths(&mut self, paths: Vec<PathBuf>, target: PathBuf, as_root: bool) {
        self.transfer(paths, target, Transfer::Copy, as_root);
    }

    /// Não alterar a área de transferência nem o recorte pendente.
    pub(in crate::gui) fn duplicate(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let parents = self.tree_parents(&paths);
        if let Some(id) = self.ctrl.start_duplicate(paths) {
            self.refresh_tree_after(id, parents);
            self.show_ops_panel();
        } else {
            self.toast(self.ctrl.state.status.clone(), ToastKind::Error);
        }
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
                // Vem marcado sem a extensão, para digitar só o nome novo.
                let stem = match item.name.rfind('.') {
                    Some(dot) if dot > 0 && !item.is_directory => dot,
                    _ => item.name.len(),
                };
                self.rename_text = TextEdit::new(item.name.as_str());
                self.rename_text.set_selection(0, stem);
                self.rename = Some(idx);
                self.focus = Some("rename");
                self.scroll_to_row = Some(row);
            }
        }
    }

    /// Aplica as respostas dos seletores do sistema. Devolve `true` se chegou alguma.
    pub fn handle_dialog_outcomes(&mut self) -> bool {
        let mut received = false;
        while let Some(outcome) = self.dialogs.poll() {
            received = true;
            match outcome {
                DialogOutcome::Cancelled => {}
                DialogOutcome::Picked(purpose, path) => self.apply_dialog(purpose, path),
                DialogOutcome::Unavailable(purpose, start) => {
                    self.open_path_input(purpose, &start);
                }
            }
        }
        received
    }

    pub fn apply_dialog(&mut self, purpose: DialogPurpose, path: PathBuf) {
        match purpose {
            DialogPurpose::HistoryFolder => self
                .settings_view
                .history_dir
                .replace_text(path.to_string_lossy().into_owned()),
            DialogPurpose::CopyAsRootTo(paths) => self.import_paths(paths, path, true),
            DialogPurpose::CopyTo(paths) => self.import_paths(paths, path, false),
            DialogPurpose::MoveTo(paths) => self.transfer(paths, path, Transfer::Move, false),
            DialogPurpose::MoveAsRootTo(paths) => self.transfer(paths, path, Transfer::Move, true),
            DialogPurpose::ExportTree(dir) => self.ctrl.export_directory_tree_async(dir, path),
            DialogPurpose::ExportResults {
                items,
                files,
                include_lines,
            } => self
                .ctrl
                .export_search_results_async(path, items, files, include_lines),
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
    use crate::gui::app::tests::{Folder, open};

    /// A resposta chega de outra thread, sem um clique ou uma tecla que refaça a tela.
    #[test]
    fn o_aviso_da_colagem_aparece_assim_que_a_resposta_chega() {
        let dir = Folder::new("colar-nela");
        let mut rt = open(&dir.0, (1000.0, 600.0), true);
        rt.state.paste_request = Request::Done(Ok(Paste {
            source: desktop::ClipboardFiles {
                paths: vec![dir.0.clone()],
                cut: true,
                readable: true,
            },
            target: dir.0.join("sub"),
            as_root: false,
        }));
        rt.frame(1.0 / 60.0);
        assert!(matches!(rt.state.modal, Some(Modal::Message { .. })));
        assert!(rt.find("dismiss").is_some(), "o aviso está na tela");
    }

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
