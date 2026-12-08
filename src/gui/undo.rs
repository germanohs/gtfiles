//! Desfazer (Ctrl+Z) no estilo do Explorador do Windows.
//!
//! Desfazível: renomear, nova pasta, novo arquivo vazio, copiar (remove as cópias criadas) e
//! mover (move de volta). Exclusão é permanente no GT Files e não pode ser desfeita.
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::app::{GtApp, ToastKind, Transfer};
use super::modals::Modal;

#[derive(Debug, Clone)]
pub enum UndoAction {
    Rename { from: PathBuf, to: PathBuf },
    CreatedFolder(PathBuf),
    CreatedFile(PathBuf),
    /// Itens criados por uma cópia (desfazer = excluir as cópias, com confirmação).
    Copied { created: Vec<PathBuf> },
    /// Itens movidos: (onde estão agora, pasta de origem).
    Moved { items: Vec<(PathBuf, PathBuf)> },
}

impl UndoAction {
    pub fn label(&self) -> String {
        match self {
            UndoAction::Rename { to, .. } => tf!("renomear “{}”", "rename “{}”", name(to)),
            UndoAction::CreatedFolder(p) => tf!("criar a pasta “{}”", "create the folder “{}”", name(p)),
            UndoAction::CreatedFile(p) => tf!("criar o arquivo “{}”", "create the file “{}”", name(p)),
            UndoAction::Copied { created } => tf!("copiar {} item(ns)", "copy {} item(s)", created.len()),
            UndoAction::Moved { items } => tf!("mover {} item(ns)", "move {} item(s)", items.len()),
        }
    }
}

fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// Cópia/movimentação em andamento: o que havia no destino antes, para descobrir o que foi criado.
#[derive(Debug, Clone)]
pub struct PendingTransfer {
    pub kind: Transfer,
    pub target: PathBuf,
    pub before: HashSet<OsString>,
    pub sources: Vec<PathBuf>,
}

/// "nome (2).txt" → "nome.txt": tira o sufixo que o motor põe quando o nome já existe no destino.
fn strip_conflict_suffix(name: &str) -> Option<String> {
    let open = name.rfind(" (")?;
    let close = open + name[open..].find(')')?;
    name[open + 2..close].parse::<u32>().ok()?;
    Some(format!("{}{}", &name[..open], &name[close + 1..]))
}

/// Pasta de origem de um item que apareceu no destino (mesmo nome de uma origem, ou esse nome
/// com sufixo de conflito); `None` quando ele não veio desta operação.
fn origin_of(created: &OsStr, by_name: &HashMap<OsString, PathBuf>) -> Option<PathBuf> {
    by_name.get(created).cloned().or_else(|| {
        let base = strip_conflict_suffix(created.to_str()?)?;
        by_name.get(OsStr::new(&base)).cloned()
    })
}

pub fn snapshot_names(dir: &Path) -> HashSet<OsString> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default()
}

#[derive(Default)]
pub struct UndoStack {
    pub actions: Vec<UndoAction>,
    pub pending: HashMap<u64, PendingTransfer>,
}

impl UndoStack {
    pub fn push(&mut self, a: UndoAction) {
        self.actions.push(a);
        if self.actions.len() > 100 {
            self.actions.remove(0);
        }
    }
}

impl GtApp {
    /// Chamado quando uma cópia/movimentação termina: registra o que pode ser desfeito.
    pub fn undo_on_operation_finished(&mut self, id: u64) {
        let Some(p) = self.undo.pending.remove(&id) else { return };
        let by_name: HashMap<OsString, PathBuf> = p
            .sources
            .iter()
            .filter_map(|s| Some((s.file_name()?.to_os_string(), s.parent()?.to_path_buf())))
            .collect();
        // Só entra o que apareceu no destino E veio desta operação: algo criado ali por outro
        // programa no meio tempo nunca é apagado nem "movido de volta" pelo desfazer.
        let mut items: Vec<(PathBuf, PathBuf)> = snapshot_names(&p.target)
            .difference(&p.before)
            .filter_map(|n| Some((p.target.join(n), origin_of(n, &by_name)?)))
            .collect();
        items.sort();
        if items.is_empty() {
            return;
        }
        self.undo.push(match p.kind {
            Transfer::Copy => UndoAction::Copied { created: items.into_iter().map(|(now, _)| now).collect() },
            Transfer::Move => UndoAction::Moved { items },
        });
    }

    pub fn undo_last(&mut self) {
        let Some(action) = self.undo.actions.pop() else {
            self.toast(t!("Nada para desfazer.", "Nothing to undo."), ToastKind::Info);
            return;
        };
        let label = action.label();
        let res: Result<(), String> = match action {
            UndoAction::Rename { from, to } => crate::app::file_operations::safe_rename(&to, &from)
                .map_err(|e| e.to_string()),
            UndoAction::CreatedFolder(p) => std::fs::remove_dir(&p).map_err(|e| {
                if e.kind() == std::io::ErrorKind::DirectoryNotEmpty {
                    t!("a pasta já não está vazia", "the folder is no longer empty").to_string()
                } else {
                    e.to_string()
                }
            }),
            UndoAction::CreatedFile(p) => match std::fs::metadata(&p) {
                Ok(m) if m.len() == 0 => std::fs::remove_file(&p).map_err(|e| e.to_string()),
                Ok(_) => Err(t!("o arquivo já tem conteúdo", "the file already has content").to_string()),
                Err(e) => Err(e.to_string()),
            },
            UndoAction::Copied { created } => {
                // Remover as cópias é exclusão permanente: confirma como qualquer exclusão.
                self.modal = Some(Modal::ConfirmDelete { paths: created, as_root: false });
                return;
            }
            UndoAction::Moved { items } => {
                // Agrupa por pasta de origem e move de volta com o motor (rename instantâneo no mesmo disco).
                let mut groups: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
                for (now, origin) in items {
                    groups.entry(origin).or_default().push(now);
                }
                for (origin, paths) in groups {
                    self.ctrl.start_move(paths, origin, crate::app::file_operations::CopyConflictMode::Rename);
                }
                self.show_ops_panel();
                self.toast(tf!("Desfazendo: {label}", "Undoing: {label}"), ToastKind::Info);
                return;
            }
        };
        match res {
            Ok(()) => {
                self.toast(tf!("Desfeito: {label}", "Undone: {label}"), ToastKind::Success);
                self.reload_keep_selection();
            }
            Err(e) => self.toast(tf!("Não foi possível desfazer {label}: {e}", "Could not undo {label}: {e}"), ToastKind::Error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desfazer_so_reconhece_itens_da_propria_operacao() {
        let by_name: HashMap<OsString, PathBuf> = [("a.tar.gz", "/origem"), ("Pasta", "/outra")]
            .into_iter()
            .map(|(n, d)| (OsString::from(n), PathBuf::from(d)))
            .collect();
        let origin = |n: &str| origin_of(OsStr::new(n), &by_name);
        assert_eq!(origin("a.tar.gz"), Some(PathBuf::from("/origem")));
        assert_eq!(origin("a.tar (2).gz"), Some(PathBuf::from("/origem")));
        assert_eq!(origin("Pasta (3)"), Some(PathBuf::from("/outra")));
        // Criado no destino por outro programa durante a operação: fica de fora.
        assert_eq!(origin("download.part"), None);
        assert_eq!(origin("Pasta (x)"), None);
    }
}
