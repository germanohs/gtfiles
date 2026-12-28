//! Permissões de acesso do Linux. A varredura termina antes de qualquer escrita.
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::{DirEntryExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{FileOperationService, OperationLog};
use crate::core::operation_progress::{
    CancelToken, OperationPhase, OperationResult, ProgressCallback,
};
use crate::core::parallel::{IoJob, for_each_batched, walk_jobs};
use crate::platform::fs_ops::{handle_path, permission_handle, set_handle_mode};

/// Apenas os bits marcados na máscara são alterados. Os bits especiais ficam fora dela.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermissionBits {
    pub mask: u32,
    pub value: u32,
}

impl PermissionBits {
    pub fn apply(self, current: u32) -> u32 {
        let mask = self.mask & 0o777;
        (current & !mask) | (self.value & mask)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PermissionChange {
    pub files: PermissionBits,
    pub folders: PermissionBits,
    pub recursive: bool,
}

/// Identidade do item que foi exibido em Propriedades.
#[derive(Clone, Debug)]
pub struct PermissionTarget {
    pub(crate) path: PathBuf,
    dev: u64,
    ino: u64,
    folder: bool,
}

impl PermissionTarget {
    pub fn from_metadata(path: PathBuf, meta: &Metadata) -> Option<Self> {
        (meta.is_file() || meta.is_dir()).then(|| Self {
            path,
            dev: meta.dev(),
            ino: meta.ino(),
            folder: meta.is_dir(),
        })
    }

    fn open(&self) -> io::Result<(File, u32)> {
        let file = permission_handle(&self.path)?;
        let meta = file.metadata()?;
        let same_type = if self.folder {
            meta.is_dir()
        } else {
            meta.is_file()
        };
        if !same_type || self.dev != meta.dev() || self.ino != meta.ino() {
            return Err(io::Error::other(t!(
                "O item mudou ou pertence a outro volume. Confira as propriedades.",
                "The item changed or is on a different volume. Check its properties."
            )));
        }
        Ok((file, meta.mode() & 0o7777))
    }

    fn change(&self, rule: PermissionBits, log: &OperationLog) {
        let result = self.open().and_then(|(file, current)| {
            let new = rule.apply(current);
            if new != current {
                set_handle_mode(&file, new)?;
            }
            Ok(())
        });
        match result {
            Err(err) => log.record_error(&self.path, &err),
            Ok(()) if self.folder => log.metrics.complete_directory(),
            Ok(()) => log.metrics.complete_file(0, false),
        }
        log.metrics.current_path(&self.path);
    }
}

/// Os irmãos compartilham a pasta. Evita guardar o caminho completo por arquivo.
struct FileBatch {
    parent: Arc<PathBuf>,
    dev: u64,
    entries: Vec<(OsString, u64)>,
}

#[derive(Default)]
struct Inventory {
    files: Vec<FileBatch>,
    folders: Vec<PermissionTarget>,
}

impl Inventory {
    fn scan(
        &mut self,
        dir: &PermissionTarget,
        enqueue: &mut dyn FnMut(PermissionTarget),
        files: bool,
        log: &OperationLog,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let (handle, _) = dir.open()?;
        let children = match fs::read_dir(handle_path(&handle)) {
            Ok(children) => children,
            Err(err) => {
                // Ainda é possível mudar o modo da própria pasta sem lê-la.
                log.record_error(&dir.path, &err);
                return Ok(());
            }
        };
        let mut entries = Vec::new();
        let parent = Arc::new(dir.path.clone());
        for entry in children {
            if cancel.is_cancelled() {
                break;
            }
            let (ty, e) = match entry.and_then(|e| Ok((e.file_type()?, e))) {
                Ok(pair) => pair,
                Err(err) => {
                    log.record_error(&dir.path, &err);
                    continue;
                }
            };
            if ty.is_dir() {
                enqueue(PermissionTarget {
                    path: dir.path.join(e.file_name()),
                    dev: dir.dev,
                    ino: e.ino(),
                    folder: true,
                });
            } else if files && ty.is_file() {
                entries.push((e.file_name(), e.ino()));
                if entries.len() == 128 {
                    self.batch(&parent, dir.dev, std::mem::take(&mut entries), log);
                }
            }
        }
        self.batch(&parent, dir.dev, entries, log);
        Ok(())
    }

    fn batch(
        &mut self,
        parent: &Arc<PathBuf>,
        dev: u64,
        entries: Vec<(OsString, u64)>,
        log: &OperationLog,
    ) {
        if !entries.is_empty() {
            log.metrics.add_found_totals(entries.len() as u64, 0, 0);
            self.files.push(FileBatch {
                parent: parent.clone(),
                dev,
                entries,
            });
        }
    }
}

impl FileOperationService {
    pub fn change_permissions(
        &self,
        targets: &[PermissionTarget],
        change: PermissionChange,
        cancel: &CancelToken,
        callback: Option<ProgressCallback>,
    ) -> OperationResult {
        let log = OperationLog::start(callback, self.profile.refresh_interval_seconds);
        let job = IoJob::start();
        let files = change.files.mask & 0o777 != 0;
        let folders = change.folders.mask & 0o777 != 0;
        if !files && !folders {
            return log.finish(cancel);
        }
        let mut selected = Vec::new();
        let mut dirs = Vec::new();
        let mut seen = HashSet::new();
        let roots: HashSet<&Path> = targets
            .iter()
            .filter(|t| t.folder && change.recursive)
            .map(|t| t.path.as_path())
            .collect();
        let root = if roots.is_empty() {
            None
        } else {
            fs::metadata("/").ok()
        };
        for item in targets {
            if cancel.is_cancelled() {
                return log.finish(cancel);
            }
            if !seen.insert(&item.path)
                || (change.recursive && item.path.ancestors().skip(1).any(|p| roots.contains(p)))
            {
                continue;
            }
            if item.folder {
                if change.recursive
                    && (item.path == Path::new("/")
                        || root
                            .as_ref()
                            .is_some_and(|r| item.dev == r.dev() && item.ino == r.ino()))
                {
                    return log.reject(
                        t!(
                            "Selecione uma pasta dentro do sistema de arquivos.",
                            "Select a folder inside the file system."
                        ),
                        cancel,
                    );
                }
                dirs.push(item.clone());
            } else if files {
                selected.push(item);
            }
        }
        drop(seen);
        drop(roots);
        log.metrics.add_found_totals(selected.len() as u64, 0, 0);
        let mut levels = BTreeMap::<usize, Vec<PermissionTarget>>::new();
        let mut batches = Vec::new();
        let inventory = if change.recursive {
            walk_jobs(
                dirs,
                job.budget(self.profile.scanners),
                cancel,
                |plan: &mut Inventory, dir, enqueue| {
                    if let Err(err) = plan.scan(&dir, enqueue, files, &log, cancel) {
                        log.record_error(&dir.path, &err);
                        return;
                    }
                    if folders {
                        log.metrics.found_directory(&dir.path);
                        plan.folders.push(dir);
                    }
                },
            )
        } else {
            if folders {
                log.metrics.add_found_totals(0, dirs.len() as u64, 0);
            }
            vec![Inventory {
                files: Vec::new(),
                folders: dirs,
            }]
        };
        for plan in inventory {
            batches.extend(plan.files);
            if folders {
                for dir in plan.folders {
                    levels
                        .entry(dir.path.components().count())
                        .or_default()
                        .push(dir);
                }
            }
        }
        if cancel.is_cancelled() {
            return log.finish(cancel);
        }
        log.phase(OperationPhase::ChangingPermissions);
        let workers = job.budget(self.profile.workers);
        for_each_batched(
            &selected,
            workers,
            32,
            cancel,
            "gt-mode",
            || (),
            |_, item| item.change(change.files, &log),
        );
        for_each_batched(
            &batches,
            workers,
            1,
            cancel,
            "gt-mode",
            || (),
            |_, batch| {
                for (name, ino) in &batch.entries {
                    if cancel.is_cancelled() {
                        break;
                    }
                    PermissionTarget {
                        path: batch.parent.join(name),
                        dev: batch.dev,
                        ino: *ino,
                        folder: false,
                    }
                    .change(change.files, &log);
                }
            },
        );
        drop(batches);
        // Remover a passagem pela pasta pai antes das filhas impediria o acesso a elas.
        for dirs in levels.into_values().rev() {
            if cancel.is_cancelled() {
                break;
            }
            for_each_batched(
                &dirs,
                workers,
                8,
                cancel,
                "gt-mode-dir",
                || (),
                |_, dir| dir.change(change.folders, &log),
            );
        }
        log.finish(cancel)
    }
}
