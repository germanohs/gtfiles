//! Itens da lista, ordenação, formatação de tamanho e data, e caminho em partes.
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::cmp::Ordering;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// UI-agnostic semantic icon classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Executable,
    Pdf,
    Spreadsheet,
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatchLine {
    pub line_number: u64,
    pub text: String,
    /// Intervalos em bytes (start, end) garantidamente válidos em UTF-8 dentro de `text`.
    pub matches: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSearchSummary {
    pub matching_lines: u64,
    pub lines: Vec<ContentMatchLine>,
    pub preview_truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ExplorerItem {
    pub full_path: PathBuf,
    pub name: String,
    pub is_directory: bool,
    pub is_symlink: bool,
    pub created: Option<Timestamp>,
    pub modified: Option<Timestamp>,
    pub accessed: Option<Timestamp>,
    pub extension: String,
    pub size: u64,
    pub content_matches: Option<ContentSearchSummary>,
}

impl ExplorerItem {
    pub(crate) fn file_extension(path: &Path) -> String {
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_uppercase()
    }

    pub fn from_metadata(full_path: PathBuf, name: String, lstat_meta: &Metadata) -> Self {
        let is_symlink = lstat_meta.file_type().is_symlink();
        let is_directory = if is_symlink {
            fs::metadata(&full_path)
                .map(|m| m.is_dir())
                .unwrap_or(false)
        } else {
            lstat_meta.is_dir()
        };
        let extension = if is_directory {
            String::new()
        } else {
            Self::file_extension(Path::new(&name))
        };
        let size = if is_directory { 0 } else { lstat_meta.len() };
        Self {
            full_path,
            name,
            is_directory,
            is_symlink,
            created: lstat_meta
                .created()
                .ok()
                .and_then(|t| Timestamp::try_from(t).ok()),
            modified: lstat_meta
                .modified()
                .ok()
                .and_then(|t| Timestamp::try_from(t).ok()),
            accessed: lstat_meta
                .accessed()
                .ok()
                .and_then(|t| Timestamp::try_from(t).ok()),
            extension,
            size,
            content_matches: None,
        }
    }

    pub fn from_path(path: &Path) -> std::io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Ok(Self::from_metadata(path.to_path_buf(), name, &meta))
    }

    pub fn type_label(&self) -> String {
        if self.is_symlink && self.is_directory {
            t!("Link simbólico (pasta)", "Symbolic link (folder)").to_string()
        } else if self.is_symlink {
            t!("Link simbólico", "Symbolic link").to_string()
        } else if self.is_directory {
            t!("Pasta de arquivos", "File folder").to_string()
        } else if self.extension.is_empty() {
            t!("Arquivo", "File").to_string()
        } else {
            tf!("Arquivo {}", "{} file", self.extension)
        }
    }

    pub fn icon_kind(&self) -> IconKind {
        if self.is_directory {
            return IconKind::Folder;
        }
        match self.extension.as_str() {
            "PNG" | "JPG" | "JPEG" | "WEBP" | "GIF" | "SVG" | "BMP" | "AVIF" => IconKind::Image,
            "MP4" | "MOV" | "MKV" | "WEBM" | "AVI" => IconKind::Video,
            "MP3" | "WAV" | "FLAC" | "OGG" | "OPUS" => IconKind::Audio,
            "ZIP" | "RAR" | "7Z" | "TAR" | "GZ" | "XZ" | "ZST" | "BZ2" => IconKind::Archive,
            "EXE" | "MSI" | "SH" | "APPIMAGE" | "DEB" | "RPM" | "BAT" | "CMD" | "PS1" => {
                IconKind::Executable
            }
            "PDF" => IconKind::Pdf,
            "XLSX" | "XLS" | "CSV" | "ODS" => IconKind::Spreadsheet,
            _ => IconKind::Document,
        }
    }

    pub fn size_display(&self) -> String {
        if self.is_directory {
            "—".to_string()
        } else {
            format_size(self.size)
        }
    }

    pub fn extension_display(&self) -> String {
        if self.is_directory || self.extension.is_empty() {
            "—".to_string()
        } else {
            self.extension.to_lowercase()
        }
    }

    pub fn location(&self) -> String {
        self.full_path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// O local a partir do nome da pasta pesquisada `root`. Fora dela, o caminho inteiro.
    pub fn location_from(&self, root: &Path) -> String {
        let above = root.parent();
        let short = above.and_then(|above| self.full_path.parent()?.strip_prefix(above).ok());
        short.map_or_else(|| self.location(), |path| path.to_string_lossy().into())
    }

    pub fn modified_short(&self) -> String {
        format_datetime_short(self.modified)
    }

    pub fn modified_full(&self) -> String {
        format_datetime_full(self.modified)
    }

    pub fn created_full(&self) -> String {
        format_datetime_full(self.created)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Modified,
    Extension,
    Size,
    Location,
}

impl SortColumn {
    /// O sentido do primeiro clique na coluna: textos de A a Z, os maiores e os mais recentes
    /// primeiro.
    pub fn starts_ascending(self) -> bool {
        !matches!(self, Self::Size | Self::Modified)
    }

    /// Clicar de novo inverte a direção, inclusive durante uma ordenação pendente.
    pub(crate) fn after(self, (current, ascending): (Self, bool)) -> (Self, bool) {
        (
            self,
            if current == self {
                !ascending
            } else {
                self.starts_ascending()
            },
        )
    }
}

/// Comparador canônico do explorador: pastas sempre no topo e a coluna escolhida. Os empates saem
/// pelo nome e pelo local, para a ordem não depender de qual arquivo foi achado primeiro.
fn compare_items(
    a: &ExplorerItem,
    b: &ExplorerItem,
    column: SortColumn,
    ascending: bool,
    location: impl FnOnce() -> Ordering,
) -> Ordering {
    match b.is_directory.cmp(&a.is_directory) {
        Ordering::Equal => {}
        ord => return ord,
    }
    let primary = match column {
        SortColumn::Name => compare_ci(&a.name, &b.name),
        SortColumn::Modified => a.modified.cmp(&b.modified),
        SortColumn::Extension => compare_ci(&a.extension, &b.extension),
        SortColumn::Size => a.size.cmp(&b.size),
        SortColumn::Location => location(),
    };
    let mut order = directed(primary, ascending);
    if column != SortColumn::Name {
        order = order.then_with(|| compare_ci(&a.name, &b.name));
    }
    if column == SortColumn::Location {
        order.then_with(|| a.full_path.as_os_str().cmp(b.full_path.as_os_str()))
    } else {
        order.then_with(|| compare_paths(a, b))
    }
}

fn directed(order: Ordering, ascending: bool) -> Ordering {
    if ascending { order } else { order.reverse() }
}

fn parent(item: &ExplorerItem) -> &Path {
    item.full_path.parent().unwrap_or(Path::new(""))
}

fn compare_locations(a: &ExplorerItem, b: &ExplorerItem) -> Ordering {
    let (left, right) = (parent(a), parent(b));
    if left.as_os_str() == right.as_os_str() {
        Ordering::Equal
    } else {
        compare_ci(&left.to_string_lossy(), &right.to_string_lossy())
    }
}

fn compare_paths(a: &ExplorerItem, b: &ExplorerItem) -> Ordering {
    compare_locations(a, b).then_with(|| a.full_path.as_os_str().cmp(b.full_path.as_os_str()))
}

fn sort_large_names(items: &[ExplorerItem], indices: &mut [usize], ascending: bool) {
    use rayon::prelude::*;
    // Alguns sistemas já entregam os nomes em ordem. Se a ordem for
    // estritamente inversa, podemos virá-la sem trocar itens empatados.
    let inverted = |x: usize, y: usize| {
        let (a, b) = (&items[x], &items[y]);
        compare_items(a, b, SortColumn::Name, ascending, || {
            compare_locations(a, b)
        })
        .is_gt()
    };
    let reverse = inverted(indices[0], indices[1]);
    if indices
        .par_windows(2)
        .all(|p| inverted(p[0], p[1]) == reverse)
    {
        if reverse {
            indices.reverse();
        }
        return;
    }
    // Concentre os dados mais consultados em um vetor pequeno. Só os empates
    // por nome precisam voltar aos itens completos para comparar os caminhos.
    let names: Vec<_> = items
        .par_iter()
        .map(|item| (item.is_directory, item.name.as_str()))
        .collect();
    indices.par_sort_by(|&x, &y| {
        let ((dir_a, a), (dir_b, b)) = (names[x], names[y]);
        dir_b
            .cmp(&dir_a)
            .then_with(|| directed(compare_ci(a, b), ascending))
            .then_with(|| compare_paths(&items[x], &items[y]))
    });
}

/// Acima deste número de itens, a interface libera o clique e o motor usa o Rayon.
pub(crate) const PARALLEL_SORT_THRESHOLD: usize = 20_000;

/// Ordena índices sobre `items`, sem mover os itens.
pub fn sort_indices(
    items: &[ExplorerItem],
    indices: &mut [usize],
    column: SortColumn,
    ascending: bool,
) {
    use rayon::prelude::*;
    // Um filtro estreito não deve percorrer a lista toda para preparar as chaves.
    let dense = indices.len() > PARALLEL_SORT_THRESHOLD && indices.len() >= items.len().div_ceil(2);
    if dense && column == SortColumn::Name {
        sort_large_names(items, indices, ascending);
        return;
    }
    // Em resultados grandes, achar a pasta e validar o UTF-8 a cada comparação
    // custa mais que ordenar. As referências duram apenas enquanto ordenamos.
    let locations = (dense && column == SortColumn::Location).then(|| {
        items
            .par_iter()
            .map(|item| parent(item).to_string_lossy())
            .collect::<Vec<_>>()
    });
    let cmp = |&x: &usize, &y: &usize| {
        let (a, b) = (&items[x], &items[y]);
        compare_items(a, b, column, ascending, || match &locations {
            Some(paths) if paths[x] == paths[y] => Ordering::Equal,
            Some(paths) => compare_ci(&paths[x], &paths[y]),
            None => compare_locations(a, b),
        })
    };
    if indices.len() > PARALLEL_SORT_THRESHOLD {
        indices.par_sort_by(cmp);
    } else {
        indices.sort_by(cmp);
    }
}

pub fn compare_ci(left: &str, right: &str) -> Ordering {
    // Caminhos quase sempre compartilham um prefixo longo. Ignore bytes iguais
    // e só decodifique Unicode quando uma diferença exigir a conversão de caixa.
    for (i, (a, b)) in left.bytes().zip(right.bytes()).enumerate() {
        if a == b {
            continue;
        }
        if !a.is_ascii() || !b.is_ascii() {
            let start = left.floor_char_boundary(i);
            return left[start..]
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(right[start..].chars().flat_map(char::to_lowercase))
                .then_with(|| left.cmp(right));
        }
        let ord = a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase());
        if ord != Ordering::Equal {
            return ord;
        }
    }
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

pub fn sort_places_ci(places: &mut [Place]) {
    places.sort_by(|a, b| {
        compare_ci(&a.name, &b.name)
            .then_with(|| compare_ci(&a.path.to_string_lossy(), &b.path.to_string_lossy()))
    });
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub name: String,
    pub path: PathBuf,
}

pub fn build_breadcrumbs(path: &Path) -> Vec<Crumb> {
    let mut chain = Vec::new();
    let mut current = Some(path);
    while let Some(dir) = current {
        let name = match dir.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => {
                let s = dir.to_string_lossy().into_owned();
                if s.is_empty() { "/".to_string() } else { s }
            }
        };
        chain.push(Crumb {
            name,
            path: dir.to_path_buf(),
        });
        current = dir.parent();
    }
    chain.reverse();
    chain
}

pub fn folder_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub(crate) fn push_grouped_u64(out: &mut String, mut value: u64) {
    let sep = if crate::i18n::is_en() { b',' } else { b'.' };
    let mut buf = [0u8; 26];
    let mut pos = buf.len();
    let mut digits = 0usize;
    loop {
        if digits > 0 && digits.is_multiple_of(3) {
            pos -= 1;
            buf[pos] = sep;
        }
        pos -= 1;
        buf[pos] = b'0' + (value % 10) as u8;
        value /= 10;
        digits += 1;
        if value == 0 {
            break;
        }
    }
    // SAFETY: buf[pos..] contains only ASCII digits and ',' / '.'.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[pos..]) });
}

pub(crate) fn fmt_rate(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "—".into();
    }
    let mut rate = format_size(bps as u64);
    rate.push_str("/s");
    rate
}

pub(crate) fn fmt_eta(remaining: u64, bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 || remaining == 0 {
        return "—".into();
    }
    let raw = remaining as f64 / bps;
    if !raw.is_finite() || raw <= 0.0 {
        return "—".into();
    }
    if raw < 1.0 {
        return "< 1s".into();
    }
    let secs = raw.ceil() as u64;
    if secs >= 3600 {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

pub fn format_integer(value: u64) -> String {
    let mut out = String::with_capacity(26);
    push_grouped_u64(&mut out, value);
    out
}

/// "1 pasta", "2 pastas": o substantivo fica no singular só quando a contagem é 1.
pub fn count_label(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", format_integer(n), if n == 1 { one } else { many })
}

/// Contagem de pastas e arquivos da barra de status.
pub fn directory_counts(dirs: u64, files: u64) -> String {
    let dirs = count_label(dirs, t!("pasta", "folder"), t!("pastas", "folders"));
    let files = count_label(files, t!("arquivo", "file"), t!("arquivos", "files"));
    format!("{dirs} · {files}")
}

/// O status é só a contagem de `directory_counts`, em qualquer idioma (sem aviso acrescentado)?
pub fn is_directory_counts(status: &str) -> bool {
    let count = |part: &str, words: [&str; 4]| {
        part.split_once(' ').is_some_and(|(n, word)| {
            words.contains(&word)
                && n.bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
        })
    };
    status.split_once(" · ").is_some_and(|(dirs, files)| {
        count(dirs, ["pasta", "pastas", "folder", "folders"])
            && count(files, ["arquivo", "arquivos", "file", "files"])
    })
}

pub fn format_decimal(value: f64, decimals: usize) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(26);
    let _ = write!(out, "{value:.decimals$}");
    let (group, decimal) = if crate::i18n::is_en() {
        (',', ".")
    } else {
        ('.', ",")
    };
    let mut pos = out.len();
    if let Some(dot) = out.find('.') {
        out.replace_range(dot..=dot, decimal);
        pos = dot;
    }
    let sign = usize::from(out.starts_with('-'));
    while pos > sign + 3 {
        pos -= 3;
        out.insert(pos, group);
    }
    out
}

pub fn format_size(size: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * 1024 * 1024;
    if size < KB {
        let mut out = String::with_capacity(8);
        push_grouped_u64(&mut out, size);
        out.push_str(" B");
        return out;
    }
    // A unidade sai do valor já arredondado: 1.048.575 B seria "1.024,0 KB".
    let (unit, label, decimals) = if size < MB - KB / 20 {
        (KB, " KB", 1)
    } else if size < GB - MB / 20 {
        (MB, " MB", 1)
    } else {
        (GB, " GB", 2)
    };
    let mut out = format_decimal(size as f64 / unit as f64, decimals);
    out.push_str(label);
    out
}

pub fn format_elapsed_precise(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        total_secs / 3_600,
        (total_secs / 60) % 60,
        total_secs % 60,
        duration.subsec_millis()
    )
}

pub fn format_datetime_short(dt: Option<Timestamp>) -> String {
    format_datetime(dt, "%d/%m/%Y %H:%M")
}

pub fn format_datetime_full(dt: Option<Timestamp>) -> String {
    format_datetime(dt, "%d/%m/%Y  %H:%M:%S")
}

fn format_datetime(dt: Option<Timestamp>, format: &str) -> String {
    dt.map(|ts| {
        TimeZone::system()
            .to_datetime(ts)
            .strftime(format)
            .to_string()
    })
    .unwrap_or_else(|| "—".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_order_matches_unicode_reference() {
        let names = [
            "", "A", "a", "ab", "Ab", "aB", "aç", "aá", "AÇ", "Aé", "á", "ä", "áa", "áñ", "ÁN",
            "İ", "i", "i\u{307}", "ß", "💾", "💿", "ς", "Σ", "σ", "ſ", "S",
        ];
        for a in names {
            for b in names {
                let expected = a
                    .chars()
                    .flat_map(char::to_lowercase)
                    .cmp(b.chars().flat_map(char::to_lowercase))
                    .then_with(|| a.cmp(b));
                assert_eq!(compare_ci(a, b), expected, "{a} vs {b}");
            }
        }
    }
}
