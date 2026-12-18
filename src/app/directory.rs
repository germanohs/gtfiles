//! Listagem de pastas, prévias limitadas e monitoramento das alterações.
//! A leitura atual do disco sempre substitui a prévia em cache.
use super::state::TreeNodeData;
use crate::core::models::{ExplorerItem, compare_ci};
use crate::core::operation_progress::CancelToken;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};
use std::{fs, time::Instant};

#[derive(Default)]
pub struct Cache(VecDeque<(PathBuf, bool, Vec<ExplorerItem>)>);
impl Cache {
    pub fn remember<'a>(
        &mut self,
        path: &Path,
        hidden: bool,
        items: impl Into<std::borrow::Cow<'a, [ExplorerItem]>>,
    ) {
        let items = items.into();
        self.0.retain(|(p, _, _)| p != path);
        if items.is_empty() || items.len() > 2048 {
            return;
        }
        self.0
            .push_front((path.to_owned(), hidden, items.into_owned()));
        self.0.truncate(8);
    }
    pub fn take(&mut self, path: &Path, hidden: bool) -> Option<Vec<ExplorerItem>> {
        let i = self
            .0
            .iter()
            .position(|(p, h, _)| p == path && *h == hidden)?;
        self.0.remove(i).map(|(_, _, v)| v)
    }
}

#[cfg(target_os = "macos")]
pub use crate::platform::macos::watch::Watch;

#[cfg(target_os = "linux")]
pub struct Watch(inotify::Inotify);
#[cfg(target_os = "linux")]
impl Watch {
    pub fn start(path: &Path) -> Option<Self> {
        use inotify::{Inotify, WatchMask as W};
        let i = Inotify::init().ok()?;
        i.watches()
            .add(
                path,
                W::CREATE
                    | W::DELETE
                    | W::CLOSE_WRITE
                    | W::ATTRIB
                    | W::MOVED_FROM
                    | W::MOVED_TO
                    | W::DELETE_SELF
                    | W::MOVE_SELF,
            )
            .ok()?;
        Some(Self(i))
    }
    pub fn changed(&mut self) -> bool {
        let mut buf = [0u8; 8192];
        match self.0.read_events(&mut buf) {
            Ok(mut events) => events.next().is_some(),
            Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
        }
    }
}

/// Lê uma pasta. Até 1 024 entradas: uma thread (mais rápido que coordenar);
/// acima disso, os nomes são lidos primeiro (`getdents64`, barato) e os metadados (`statx`)
/// em paralelo com rayon — pastas com centenas de milhares de arquivos abrem várias vezes mais rápido.
pub fn read_directory_parallel(
    path: &Path,
    show_hidden: bool,
    cancel: &CancelToken,
) -> std::io::Result<Vec<ExplorerItem>> {
    read_directory(path, show_hidden, cancel, None::<fn(Vec<ExplorerItem>)>).map(|r| r.0)
}

pub(super) fn read_directory(
    path: &Path,
    show_hidden: bool,
    cancel: &CancelToken,
    mut preview: Option<impl FnOnce(Vec<ExplorerItem>)>,
) -> std::io::Result<(Vec<ExplorerItem>, usize)> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let skipped = AtomicUsize::new(0);
    let build = |entry: fs::DirEntry| -> Option<ExplorerItem> {
        if cancel.is_cancelled() {
            return None;
        }
        let name = entry.file_name();
        if !show_hidden && name.as_encoded_bytes().first() == Some(&b'.') {
            return None;
        }
        let meta = entry
            .metadata()
            .map_err(|_| skipped.fetch_add(1, Ordering::Relaxed))
            .ok()?;
        let full = path.join(&name);
        let name = name
            .into_string()
            .unwrap_or_else(|s| s.to_string_lossy().into_owned());
        if !show_hidden && crate::platform::fs_ops::is_hidden_entry(&name, Some(&meta)) {
            return None;
        }
        Some(ExplorerItem::from_metadata(full, name, &meta))
    };
    let mut entries = Vec::with_capacity(256);
    let mut items = Vec::new();
    const PREVIEW_SIZE: usize = 512;
    let start = Instant::now();
    for entry in fs::read_dir(path)? {
        if cancel.is_cancelled() {
            return Ok((Vec::new(), 0));
        }
        match entry {
            Ok(e) => entries.push(e),
            Err(_) => {
                skipped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }
        if entries.len().is_multiple_of(256)
            && preview.is_some()
            && start.elapsed().as_millis() >= 30
        {
            items.extend(
                entries
                    .drain(..entries.len().min(PREVIEW_SIZE))
                    .filter_map(&build),
            );
            if let Some(send) = preview.take() {
                send(items.clone());
            }
        }
        if entries.len() == 65536 {
            items.par_extend(entries.par_drain(..).with_min_len(128).filter_map(&build));
            if let Some(send) = preview.take() {
                send(items.iter().take(PREVIEW_SIZE).cloned().collect());
            }
        }
    }
    if entries.len() <= 1024 {
        items.extend(entries.into_iter().filter_map(build));
    } else {
        items.par_extend(entries.into_par_iter().with_min_len(128).filter_map(build));
    }
    Ok((items, skipped.into_inner()))
}

/// A árvore lateral só precisa dos diretórios reais. Evite alocar o nome e o
/// caminho de cada arquivo ao expandir uma pasta grande.
pub(super) fn read_children(path: &Path, show_hidden: bool) -> std::io::Result<Vec<TreeNodeData>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(path)?.flatten() {
        if entry
            .file_type()
            .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            && (show_hidden || !crate::platform::fs_ops::is_hidden_dir_entry(&entry))
        {
            let name = entry
                .file_name()
                .into_string()
                .unwrap_or_else(|s| s.to_string_lossy().into_owned());
            dirs.push((name, entry.path()));
        }
    }
    dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));
    Ok(dirs
        .into_iter()
        .map(|(name, path)| TreeNodeData {
            id: 0,
            tooltip: path.to_string_lossy().into_owned(),
            path: Some(path),
            name,
            icon_name: "folder-symbolic".to_string(),
            loaded: false,
            is_placeholder: false,
            device_path: None,
            parent_disk: None,
            is_removable: false,
            is_encrypted: false,
            is_system_root: false,
        })
        .collect())
}
