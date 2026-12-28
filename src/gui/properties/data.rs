//! Dados da janela, lidos fora da interface, e a soma das subpastas.
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use kit_rune::rune::Waker;

use crate::app::folder_stats::{FolderStatistics, FolderStatisticsService};
use crate::core::models::{ExplorerItem, folder_display_name};
use crate::core::operation_progress::CancelToken;
use crate::gui::background::Request;
use crate::platform::{StorageVolume, fs_ops, storage};

pub(super) enum Source {
    Selection(Vec<PathBuf>),
    Volume(StorageVolume),
}

#[derive(Default)]
pub(super) struct Properties {
    pub(super) permissions: super::permissions::Selection,
    pub(super) count: usize,
    pub(super) item: Option<ExplorerItem>,
    pub(super) files: u64,
    pub(super) bytes: u64,
    pub(super) dirs: Vec<PathBuf>,
    pub(super) extra_props: Vec<(String, String)>,
    pub(super) symlink_target: Option<String>,
    pub(super) volume: Option<VolumeProps>,
    pub(super) warning: Option<String>,
}

pub(super) struct VolumeProps {
    pub(super) volume: StorageVolume,
    pub(super) space: Option<fs_ops::DiskSpace>,
}

impl Source {
    /// Executado fora da interface, inclusive para um único arquivo ou unidade.
    pub(super) fn read(self, cancel: &CancelToken) -> Result<Properties, String> {
        let mut props = Properties::default();
        match self {
            Self::Volume(mut volume) => {
                if cancel.is_cancelled() {
                    return Ok(props);
                }
                storage::complete_volume(&mut volume);
                let mut space = None;
                if let Some(path) = &volume.mount_point
                    && !cancel.is_cancelled()
                {
                    space = fs_ops::disk_space(path).ok();
                }
                props.volume = Some(VolumeProps { volume, space });
            }
            Self::Selection(paths) => {
                props.count = paths.len();
                for path in paths {
                    if cancel.is_cancelled() {
                        return Ok(props);
                    }
                    let metadata = match std::fs::symlink_metadata(&path) {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            let message = || format!("{}: {error}", path.display());
                            if props.count == 1 {
                                return Err(message());
                            }
                            props.warning.get_or_insert_with(message);
                            continue;
                        }
                    };
                    let is_link = fs_ops::is_link_or_reparse(&metadata);
                    let is_dir = if props.count == 1 {
                        let item = ExplorerItem::from_metadata(
                            path.clone(),
                            folder_display_name(&path),
                            &metadata,
                        );
                        props.extra_props = fs_ops::extra_properties(&metadata, item.is_directory);
                        if item.is_symlink && !cancel.is_cancelled() {
                            props.symlink_target = std::fs::read_link(&path)
                                .ok()
                                .map(|t| t.to_string_lossy().into_owned());
                        }
                        let dir = item.is_directory;
                        props.item = Some(item);
                        dir
                    } else {
                        metadata.is_dir() || (is_link && path.is_dir())
                    };
                    if is_dir {
                        if !is_link {
                            props.dirs.push(path.clone());
                        }
                    } else {
                        props.files += 1;
                        props.bytes = props.bytes.saturating_add(metadata.len());
                    }
                    props.permissions.add(path, &metadata);
                }
                props.permissions.resolve_names();
            }
        }
        Ok(props)
    }
}

impl Properties {
    pub(super) fn title(&self) -> String {
        if let Some(v) = &self.volume {
            tf!(
                "Propriedades — {}",
                "Properties — {}",
                short_name(&v.volume.display_name)
            )
        } else if let Some(item) = &self.item {
            tf!(
                "Propriedades — {}",
                "Properties — {}",
                short_name(&item.name)
            )
        } else {
            tf!(
                "Propriedades — {} itens",
                "Properties — {} items",
                self.count
            )
        }
    }

    pub(super) fn share_path(&self) -> Option<&std::path::Path> {
        self.item
            .as_ref()
            .filter(|item| {
                crate::platform::samba::AVAILABLE && item.is_directory && !item.is_symlink
            })
            .map(|item| item.full_path.as_path())
    }

    pub(super) fn action_path(&self) -> Option<(&std::path::Path, bool)> {
        if let Some(v) = &self.volume {
            v.volume.mount_point.as_deref().map(|p| (p, true))
        } else {
            self.item
                .as_ref()
                .map(|it| (it.full_path.as_path(), it.is_directory))
        }
    }
}

/// O título não quebra palavras: um nome comprido perde o meio, que a janela mostra inteiro embaixo.
fn short_name(name: &str) -> String {
    let count = name.chars().count();
    if count <= 32 {
        return name.to_owned();
    }
    let head: String = name.chars().take(20).collect();
    let tail: String = name.chars().skip(count - 11).collect();
    format!("{head}…{tail}")
}

/// Progresso intermediário e resultado ficam na janela que iniciou a varredura.
/// Fechar a janela descarta seus canais e cancela a leitura das demais pastas.
pub(super) struct FolderScan {
    pub(super) job: Request<()>,
    progress: Receiver<FolderStatistics>,
    pub(super) latest: Option<FolderStatistics>,
}

impl FolderScan {
    pub(super) fn start(
        waker: &Waker,
        props: &mut Properties,
        workers: usize,
        cancel: CancelToken,
    ) -> Self {
        let dirs = std::mem::take(&mut props.dirs);
        let (files, bytes) = (props.files, props.bytes);
        let (tx, progress) = mpsc::channel();
        let wake = waker.clone();
        let job = Request::start(waker, move || {
            FolderStatisticsService::scan_roots(
                dirs,
                workers,
                cancel,
                1,
                Some(move |mut stats: FolderStatistics| {
                    stats.files += files;
                    stats.bytes = stats.bytes.saturating_add(bytes);
                    if tx.send(stats).is_ok() {
                        wake();
                    }
                }),
            );
            Ok(())
        });
        Self {
            job,
            progress,
            latest: None,
        }
    }

    pub(super) fn error(&self) -> Option<&str> {
        match &self.job {
            Request::Done(Err(error)) => Some(error),
            _ => None,
        }
    }

    /// Devolve true quando chegaram totais novos ou a varredura terminou.
    pub(super) fn poll(&mut self) -> bool {
        if !self.job.pending() {
            return false;
        }
        let ended = self.job.poll();
        let news = self.progress.try_iter().last();
        let changed = ended || news.is_some();
        if news.is_some() {
            self.latest = news;
        }
        changed
    }
}
