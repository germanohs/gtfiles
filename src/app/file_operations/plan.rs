//! Inventário compartilhado pela cópia, pela movimentação e pela exclusão.
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::created::CreatedRoots;
use super::validate::{
    destination_snapshot, link_error, probe_destination_leaf, probe_destination_path,
    reject_symlink, same_path_error, source_metadata, special_file_error,
};
use super::{CopyConflictMode, Destination, FileSnapshot, OperationLog, TransferNames};
use crate::core::file_snapshot::EntryKind;
use crate::core::operation_progress::CancelToken;
use crate::core::parallel::{available_threads, walk_jobs};
use crate::core::paths::{RootSet, indexed_roots, unique_path};
use crate::platform::fs_ops::{
    check_exact_path, file_mode, file_snapshot_from_metadata, file_snapshot_with_id,
    is_link_or_reparse, local_disk_path, same_path, scan_dir,
};
use crate::platform::paths::name_key;

#[derive(Debug, Clone)]
pub struct PlannedFile {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub snapshot: FileSnapshot,
    pub conflict_mode: CopyConflictMode,
    pub existing_target: Option<FileSnapshot>,
}

#[derive(Debug, Clone)]
pub struct PlannedDirectory {
    pub source: PathBuf,
    pub target: Option<PathBuf>,
    pub mode: u32,
}

#[derive(Default)]
pub(super) struct OperationPlan {
    pub(super) keep_source: bool,
    pub(super) files: Vec<PlannedFile>,
    pub(super) directories: Vec<PlannedDirectory>,
    /// The selected items, normalized (the delete opens folders beneath them).
    pub(super) roots: Vec<PathBuf>,
    /// O início de `files` contém os arquivos selecionados individualmente na transferência.
    pub(super) root_files: usize,
}

/// O que já se sabe da pasta de destino de um arquivo na varredura.
#[derive(Clone, Copy)]
enum DestParent {
    /// Nada: confere o caminho inteiro.
    Unchecked,
    /// A pasta existe e foi conferida inteira: basta olhar o próprio arquivo.
    Checked,
    /// A pasta não existia: o arquivo também não; a criação e a cópia conferem de novo.
    Absent,
}

struct ScanJob {
    source: PathBuf,
    target: Option<PathBuf>,
    target_absent: bool,
}

struct Inventory<'a> {
    protected: RootSet,
    conflict_mode: CopyConflictMode,
    /// Os próprios links entram no plano. A exclusão comum os preserva e avisa.
    links: bool,
    log: &'a mut OperationLog,
    cancel: &'a CancelToken,
}

impl OperationPlan {
    pub(super) fn directory_levels(
        &self,
        path: impl Fn(&PlannedDirectory) -> Option<&Path>,
    ) -> BTreeMap<usize, Vec<&PlannedDirectory>> {
        let mut levels = BTreeMap::<_, Vec<_>>::new();
        for dir in &self.directories {
            let Some(path) = path(dir) else { continue };
            levels
                .entry(path.components().count())
                .or_default()
                .push(dir);
        }
        levels
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn scan(
        paths: &[PathBuf],
        destination: Option<Destination<'_>>,
        links: bool,
        scanners: usize,
        conflict_mode: CopyConflictMode,
        names: TransferNames,
        log: &mut OperationLog,
        cancel: &CancelToken,
    ) -> Option<Self> {
        if let Some(Destination::Folder(dest)) = destination
            && let Err(err) = check_exact_path(dest)
        {
            log.record_error(dest, &err);
            return None;
        }
        let (roots, mut protected) = indexed_roots(paths);
        if conflict_mode != CopyConflictMode::Replace {
            protected = RootSet::default();
        }
        let inventory = Inventory {
            protected,
            conflict_mode,
            links,
            log,
            cancel,
        };
        let mut plan = Self::default();
        let mut jobs = inventory.add_roots(&roots, destination, names, &mut plan)?;
        // Neste ponto só as raízes estão no plano e na fila, antes da visita aos filhos.
        if destination.is_some() {
            plan.root_files = plan.files.len();
            plan.track_roots(&jobs, &mut inventory.log.created);
        }
        // Uma pasta plana só dá trabalho a um leitor. Descobrir primeiro as subpastas evita
        // abrir dezenas de threads que ficariam esperando a mesma leitura terminar.
        let mut readers = scanners;
        if scanners > 1 && jobs.len() == 1 && local_disk_path(&jobs[0].source) {
            let first = jobs.pop().unwrap();
            if let Err(err) = inventory.scan_directory(&first, &mut plan, &mut |job| jobs.push(job))
            {
                inventory.log.record_error(&first.source, &err);
            }
            if !jobs.is_empty() {
                readers = scanners.min(available_threads().clamp(4, 32));
            }
        }
        let partial = walk_jobs(jobs, readers, cancel, |local, job, enqueue| {
            if let Err(err) = inventory.scan_directory(&job, local, enqueue) {
                inventory.log.record_error(&job.source, &err);
            }
        });
        if cancel.is_cancelled() {
            return None;
        }
        plan.roots = roots;
        plan.absorb(partial);
        Some(plan)
    }

    /// Registra o que a cópia vai criar do zero, para poder desfazer.
    fn track_roots(&self, jobs: &[ScanJob], created: &mut CreatedRoots) {
        for file in &self.files {
            if file.existing_target.is_none()
                && let Some(target) = &file.target
            {
                created.track(file.source.clone(), target.clone(), false);
            }
        }
        for job in jobs {
            if job.target_absent
                && let Some(target) = &job.target
            {
                created.track(job.source.clone(), target.clone(), true);
            }
        }
    }

    /// Junta os inventários parciais dos leitores.
    fn absorb(&mut self, mut partial: Vec<Self>) {
        // Uma pasta plana pode ter todo o inventário em um único leitor.
        if self.files.is_empty()
            && let Some(first) = partial.iter_mut().find(|part| !part.files.is_empty())
        {
            std::mem::swap(&mut self.files, &mut first.files);
        }
        self.files
            .reserve(partial.iter().map(|part| part.files.len()).sum());
        for part in partial {
            self.files.extend(part.files);
            self.directories.extend(part.directories);
        }
    }
}

impl Inventory<'_> {
    /// Confere os itens selecionados: arquivos vão para o plano, pastas voltam como fila da varredura.
    /// `None` quando a operação foi cancelada.
    fn add_roots(
        &self,
        roots: &[PathBuf],
        destination: Option<Destination<'_>>,
        mut names: TransferNames,
        plan: &mut OperationPlan,
    ) -> Option<Vec<ScanJob>> {
        let mut jobs = Vec::new();
        // Confere uma vez os ancestrais de irmãos consecutivos. Uma pasta
        // diferente nunca herda a validação da anterior.
        let mut last_parent = None;
        let mut parent = DestParent::Unchecked;
        for source in roots {
            if self.cancel.is_cancelled() {
                return None;
            }
            let dest = match destination {
                None => None,
                Some(Destination::Folder(path)) => Some(path),
                // A raiz de um volume será rejeitada por source_metadata.
                Some(Destination::BesideSource) => Some(source.parent().unwrap_or(source)),
            };
            if roots.len() > 1
                && let Some(path) = dest
                && last_parent != Some(path.as_os_str())
            {
                last_parent = Some(path.as_os_str());
                parent = if matches!(probe_destination_path(path, true), Ok(Some(_))) {
                    DestParent::Checked
                } else {
                    DestParent::Unchecked
                };
            }
            let root = self.prepare_root(source, dest, &mut names);
            match root {
                Ok((meta, target)) if meta.is_dir() => {
                    self.add_directory(source.clone(), target, parent, &mut |job| jobs.push(job));
                }
                Ok((meta, target)) if meta.is_file() || is_link_or_reparse(&meta) => {
                    self.add_file(
                        source.clone(),
                        target,
                        file_snapshot_with_id(source, &meta),
                        parent,
                        plan,
                    );
                }
                Ok(_) => self.log.record_error(source, &special_file_error()),
                Err(err) => self.log.record_error(source, &err),
            }
        }
        Some(jobs)
    }

    fn prepare_root(
        &self,
        source: &Path,
        destination: Option<&Path>,
        names: &mut TransferNames,
    ) -> io::Result<(fs::Metadata, Option<PathBuf>)> {
        let meta = source_metadata(source)?;
        if !self.links {
            reject_symlink(&meta)?;
        }
        let Some(dest) = destination else {
            return Ok((meta, None));
        };
        let candidate = names.target(source, meta.is_dir(), dest)?;
        if self.conflict_mode == CopyConflictMode::Replace && same_path(source, &candidate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "A origem e o destino são o mesmo caminho. Use Copiar com outro nome para criar uma cópia.",
                    "The source and the destination are the same path. Use Copy with another name to create a copy."
                ),
            ));
        }
        protect_selected_source(&self.protected, &candidate)?;
        // Só a primeira origem com esse nome pode mesclar um destino existente.
        let target = if self.conflict_mode == CopyConflictMode::Replace
            && names.reserved.insert(name_key(&candidate))
        {
            candidate
        } else {
            unique_path(&candidate, meta.is_dir(), &mut names.reserved)
        };
        if !meta.is_dir() && same_path(source, &target) {
            return Err(same_path_error());
        }
        Ok((meta, Some(target)))
    }

    fn scan_directory(
        &self,
        job: &ScanJob,
        plan: &mut OperationPlan,
        enqueue: &mut dyn FnMut(ScanJob),
    ) -> io::Result<()> {
        let src_dir = &job.source;
        let parent = if job.target_absent {
            DestParent::Absent
        } else {
            DestParent::Checked
        };
        let dir_meta = fs::symlink_metadata(src_dir)?;
        reject_symlink(&dir_meta)?;
        plan.directories.push(PlannedDirectory {
            source: src_dir.clone(),
            target: job.target.clone(),
            mode: file_mode(&dir_meta),
        });
        self.log.metrics.found_directory(src_dir);

        // Cada sistema lista a pasta do seu jeito e já entrega tipo e retrato dos itens.
        scan_dir(src_dir, &mut |entry_res| {
            if self.cancel.is_cancelled() {
                return false;
            }
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    self.log.record_error(src_dir, &err);
                    return true;
                }
            };
            let path = src_dir.join(&entry.name);
            let target = job.target.as_ref().map(|dir| dir.join(&entry.name));
            match entry.info {
                Err(err) => self.log.record_error(&path, &err),
                Ok((EntryKind::Link, _)) if !self.links => {
                    self.log.record_error(&path, &link_error())
                }
                Ok((EntryKind::Other, _)) => self.log.record_error(&path, &special_file_error()),
                Ok((EntryKind::Directory, _)) => self.add_directory(path, target, parent, enqueue),
                Ok((EntryKind::File | EntryKind::Link, snapshot)) => {
                    self.add_file(path, target, snapshot, parent, plan)
                }
            }
            true
        })
    }

    fn add_directory(
        &self,
        source: PathBuf,
        target: Option<PathBuf>,
        parent: DestParent,
        enqueue: &mut dyn FnMut(ScanJob),
    ) {
        let target_absent = if let Some(path) = &target {
            match self.probe_target(path, EntryKind::Directory, parent) {
                Ok(meta) => meta.is_none(),
                Err(err) => {
                    self.log.record_error(&source, &err);
                    return;
                }
            }
        } else {
            false
        };
        enqueue(ScanJob {
            source,
            target,
            target_absent,
        });
    }

    fn add_file(
        &self,
        source: PathBuf,
        target: Option<PathBuf>,
        snapshot: FileSnapshot,
        parent: DestParent,
        plan: &mut OperationPlan,
    ) {
        let mut existing_target = None;
        if let Some(path) = &target {
            match self.file_target(path, &snapshot, parent) {
                Ok(existing) => existing_target = existing,
                Err(err) => {
                    self.log.record_error(&source, &err);
                    return;
                }
            }
        }
        self.log.metrics.found_file(snapshot.len, &source);
        plan.files.push(PlannedFile {
            source,
            target,
            snapshot,
            conflict_mode: self.conflict_mode,
            existing_target,
        });
    }

    fn probe_target(
        &self,
        path: &Path,
        kind: EntryKind,
        parent: DestParent,
    ) -> io::Result<Option<fs::Metadata>> {
        protect_selected_source(&self.protected, path)?;
        // Um link dá lugar a outro, sem ser seguido. A pasta ainda é conferida antes da cópia.
        if kind == EntryKind::Link
            && let Ok(meta) = fs::symlink_metadata(path)
            && is_link_or_reparse(&meta)
        {
            return Ok(Some(meta));
        }
        let directory = kind == EntryKind::Directory;
        match parent {
            DestParent::Unchecked => probe_destination_path(path, directory),
            DestParent::Checked => probe_destination_leaf(path, directory),
            // Nada existe sob uma pasta ausente. A cópia confere de novo antes de publicar.
            DestParent::Absent => Ok(None),
        }
    }

    fn file_target(
        &self,
        target: &Path,
        snapshot: &FileSnapshot,
        parent: DestParent,
    ) -> io::Result<Option<FileSnapshot>> {
        let kind = if snapshot.is_link() {
            EntryKind::Link
        } else {
            EntryKind::File
        };
        let Some(meta) = self.probe_target(target, kind, parent)? else {
            return Ok(None);
        };
        let current = file_snapshot_from_metadata(target, &meta);
        // (0, 0) indica que o sistema não forneceu a identidade do arquivo.
        if (current.dev, current.ino) != (0, 0)
            && (current.dev, current.ino) == (snapshot.dev, snapshot.ino)
        {
            return Err(same_path_error());
        }
        if self.conflict_mode == CopyConflictMode::Replace {
            return Ok(Some(destination_snapshot(target, &meta)));
        }
        Ok(None)
    }
}

fn protect_selected_source(protected: &RootSet, target: &Path) -> io::Result<()> {
    if protected.covers(target) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "O destino coincide com uma origem selecionada ou está dentro dela. A origem foi preservada; use Copiar com outro nome.",
                "The destination matches a selected source or is inside it. The source was preserved; use Copy with another name."
            ),
        ));
    }
    Ok(())
}
