//! Bounded previews. A cached list never replaces the authoritative read_dir.
use crate::core::models::ExplorerItem;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Cache(VecDeque<(PathBuf, bool, Vec<ExplorerItem>)>);
impl Cache {
    pub fn remember(&mut self, path: &Path, hidden: bool, items: &[ExplorerItem]) {
        self.0.retain(|(p, _, _)| p != path);
        if items.is_empty() || items.len() > 2048 {
            return;
        }
        self.0.push_front((path.to_owned(), hidden, items.to_vec()));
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
