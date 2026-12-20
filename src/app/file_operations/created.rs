//! O desfazer só conhece raízes selecionadas, não os filhos nem nomes observados na pasta.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

const COMMITTED: u8 = 1;
const REJECTED: u8 = 2;

#[derive(Default)]
pub(super) struct CreatedRoots(HashMap<PathBuf, Root>);

struct Root {
    target: PathBuf,
    directory: bool,
    status: AtomicU8,
}

impl CreatedRoots {
    pub(super) fn track(&mut self, source: PathBuf, target: PathBuf, directory: bool) {
        self.0.insert(
            source,
            Root {
                target,
                directory,
                status: AtomicU8::new(0),
            },
        );
    }

    /// O temporário foi publicado, a pasta nasceu agora ou a origem foi removida.
    pub(super) fn commit(&self, source: &Path) {
        if let Some(root) = self.0.get(source) {
            root.status.fetch_or(COMMITTED, Ordering::Relaxed);
        }
    }

    /// Um erro anterior ou posterior à criação da pasta invalida só aquela árvore.
    pub(super) fn reject(&self, source: &Path) {
        if !self.0.is_empty()
            && let Some(root) = source.ancestors().find_map(|path| self.0.get(path))
        {
            root.status.fetch_or(REJECTED, Ordering::Relaxed);
        }
    }

    pub(super) fn finish(self, cancelled: bool) -> Vec<(PathBuf, PathBuf)> {
        self.0
            .into_iter()
            .filter_map(|(source, root)| {
                // Uma pasta é criada antes dos filhos. No cancelamento não se sabe se ficou completa.
                (root.status.into_inner() == COMMITTED && !(cancelled && root.directory))
                    .then_some((source, root.target))
            })
            .collect()
    }
}
