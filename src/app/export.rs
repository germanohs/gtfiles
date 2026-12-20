use crate::core::models::{ExplorerItem, compare_ci};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Exporta resultados de pesquisa para arquivo texto (herdado do `FindTextInFilesRust2`):
/// `include_lines = true` escreve arquivo + linhas correspondentes numeradas;
/// `include_lines = false` escreve somente a lista de caminhos encontrados.
pub fn export_search_results(
    path: &Path,
    items: &[ExplorerItem],
    include_lines: bool,
) -> std::io::Result<()> {
    export_items(path, items, include_lines)
}

pub(super) fn export_items<'a>(
    path: &Path,
    items: impl IntoIterator<Item = &'a ExplorerItem>,
    include_lines: bool,
) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    for item in items {
        writeln!(writer, "{}", item.full_path.display())?;
        if include_lines && let Some(ref summary) = item.content_matches {
            for line in &summary.lines {
                writeln!(
                    writer,
                    "{}",
                    tf!(
                        "\tLinha {}: {}",
                        "\tLine {}: {}",
                        line.line_number,
                        line.text
                    )
                )?;
            }
            if !summary.lines.is_empty() {
                writeln!(writer)?;
            }
        }
    }
    writer.flush()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirectoryTreeExportStats {
    pub folders: u64,
    pub files: u64,
    pub symlinks: u64,
    pub errors: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeEntryKind {
    Folder,
    File,
    Symlink,
}

fn collect_directory_tree_entries(
    dir: &Path,
    include_hidden: bool,
    entries: &mut Vec<(TreeEntryKind, PathBuf)>,
    stats: &mut DirectoryTreeExportStats,
) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        stats.errors += 1;
        return;
    };

    let mut non_dirs: Vec<(String, TreeEntryKind, PathBuf)> = Vec::new();
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();

    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            stats.errors += 1;
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            stats.errors += 1;
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        #[cfg(any(target_os = "macos", windows))]
        if !include_hidden && crate::platform::fs_ops::is_hidden_dir_entry(&entry) {
            continue;
        }
        let path = entry.path();
        if ft.is_symlink() {
            non_dirs.push((name, TreeEntryKind::Symlink, path));
        } else if ft.is_dir() {
            dirs.push((name, path));
        } else {
            non_dirs.push((name, TreeEntryKind::File, path));
        }
    }

    non_dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));
    dirs.sort_by(|a, b| compare_ci(&a.0, &b.0));

    for (_, kind, path) in non_dirs {
        match kind {
            TreeEntryKind::File => stats.files += 1,
            TreeEntryKind::Symlink => stats.symlinks += 1,
            TreeEntryKind::Folder => {}
        }
        entries.push((kind, path));
    }

    for (_, path) in dirs {
        stats.folders += 1;
        entries.push((TreeEntryKind::Folder, path.clone()));
        collect_directory_tree_entries(&path, include_hidden, entries, stats);
    }
}

/// Exporta em texto UTF-8 uma listagem recursiva ordenada (pastas e arquivos) de `root`
/// e todas as suas subpastas, sem seguir links simbólicos.
pub fn export_directory_tree(
    root: &Path,
    output_path: &Path,
    include_hidden: bool,
) -> std::io::Result<DirectoryTreeExportStats> {
    if !root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            tf!(
                "Pasta inválida ou inexistente: {}",
                "Invalid or missing folder: {}",
                root.display()
            ),
        ));
    }

    let mut entries = Vec::new();
    let mut stats = DirectoryTreeExportStats::default();
    collect_directory_tree_entries(root, include_hidden, &mut entries, &mut stats);

    let file = File::create(output_path)?;
    let mut writer = BufWriter::new(file);

    writeln!(writer, "{}", tf!("Pasta: {}", "Folder: {}", root.display()))?;
    let mut summary = tf!(
        "Total: {} pasta(s) · {} arquivo(s)",
        "Total: {} folder(s) · {} file(s)",
        stats.folders,
        stats.files
    );
    if stats.symlinks > 0 {
        summary.push_str(&tf!(
            " · {} link(s) simbólico(s)",
            " · {} symbolic link(s)",
            stats.symlinks
        ));
    }
    if stats.errors > 0 {
        summary.push_str(&tf!(
            " · {} erro(s) de leitura",
            " · {} read error(s)",
            stats.errors
        ));
    }
    writeln!(writer, "{summary}")?;
    writeln!(
        writer,
        "--------------------------------------------------------------------------------"
    )?;

    for (kind, path) in &entries {
        let tag = match kind {
            TreeEntryKind::Folder => t!("[PASTA]  ", "[FOLDER] "),
            TreeEntryKind::File => t!("[ARQUIVO]", "[FILE]   "),
            TreeEntryKind::Symlink => "[LINK]   ",
        };
        writeln!(writer, "{tag} {}", path.display())?;
    }

    writer.flush()?;
    Ok(stats)
}
