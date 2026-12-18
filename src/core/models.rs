use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use std::cmp::Ordering;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// UI-agnostic semantic icon classification. Each UI frontend maps `IconKind`
/// to its own icon theme (GTK4 symbolic names, SVG icons, etc.).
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
    Home,
    Favorite,
    HardDrive,
    RemovableDrive,
    EncryptedDrive,
    NetworkServer,
    NetworkShare,
}

impl IconKind {
    pub fn gtk_icon_name(self) -> &'static str {
        match self {
            Self::Folder => "folder-symbolic",
            Self::Image => "image-x-generic-symbolic",
            Self::Video => "video-x-generic-symbolic",
            Self::Audio => "audio-x-generic-symbolic",
            Self::Archive => "package-x-generic-symbolic",
            Self::Executable => "application-x-executable-symbolic",
            Self::Pdf => "x-office-document-symbolic",
            Self::Spreadsheet => "x-office-spreadsheet-symbolic",
            Self::Document => "text-x-generic-symbolic",
            Self::Home => "user-home-symbolic",
            Self::Favorite => "starred-symbolic",
            Self::HardDrive => "drive-harddisk-symbolic",
            Self::RemovableDrive => "drive-removable-media-symbolic",
            Self::EncryptedDrive => "changes-prevent-symbolic",
            Self::NetworkServer => "network-server-symbolic",
            Self::NetworkShare => "folder-remote-symbolic",
        }
    }

    pub fn accent_hex(self) -> &'static str {
        match self {
            Self::Folder => "#B97A10",
            Self::Pdf => "#D84B53",
            Self::Spreadsheet => "#208466",
            Self::Image => "#8757C8",
            Self::Archive => "#AF7632",
            _ => "#4777D0",
        }
    }

    pub fn background_hex(self) -> &'static str {
        match self {
            Self::Folder => "#FFF3D6",
            Self::Pdf => "#FDEDEE",
            Self::Spreadsheet => "#E5F5EE",
            Self::Image => "#F1EAFC",
            Self::Archive => "#FAF0E1",
            _ => "#ECF2FF",
        }
    }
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
            fs::metadata(&full_path).map(|m| m.is_dir()).unwrap_or(false)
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
            created: lstat_meta.created().ok().and_then(|t| Timestamp::try_from(t).ok()),
            modified: lstat_meta.modified().ok().and_then(|t| Timestamp::try_from(t).ok()),
            accessed: lstat_meta.accessed().ok().and_then(|t| Timestamp::try_from(t).ok()),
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

    pub fn icon_name(&self) -> &'static str {
        self.icon_kind().gtk_icon_name()
    }

    pub fn icon_color(&self) -> &'static str {
        self.icon_kind().accent_hex()
    }

    pub fn icon_background(&self) -> &'static str {
        self.icon_kind().background_hex()
    }

    pub fn badge_css_class(&self) -> &'static str {
        match self.icon_kind() {
            IconKind::Folder => "badge-folder",
            IconKind::Pdf => "badge-pdf",
            IconKind::Spreadsheet => "badge-sheet",
            IconKind::Image => "badge-image",
            IconKind::Archive => "badge-archive",
            _ => "badge-file",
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

    pub fn modified_short(&self) -> String {
        format_datetime_short(self.modified)
    }

    pub fn created_short(&self) -> String {
        format_datetime_short(self.created)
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
    Created,
    Extension,
    Size,
    Location,
}

impl SortColumn {
    pub fn label(self) -> &'static str {
        match self {
            SortColumn::Name => t!("Nome", "Name"),
            SortColumn::Modified => t!("Modificado em", "Date modified"),
            SortColumn::Created => t!("Criado em", "Date created"),
            SortColumn::Extension => t!("Extensão", "Extension"),
            SortColumn::Size => t!("Tamanho", "Size"),
            SortColumn::Location => t!("Local", "Location"),
        }
    }
}

pub fn sort_items(items: &mut [ExplorerItem], column: SortColumn, ascending: bool) {
    items.sort_by(|a, b| compare_items(a, b, column, ascending));
}

/// Comparador canônico do explorador: pastas sempre no topo, coluna escolhida, desempate por nome.
pub fn compare_items(
    a: &ExplorerItem,
    b: &ExplorerItem,
    column: SortColumn,
    ascending: bool,
) -> Ordering {
    match b.is_directory.cmp(&a.is_directory) {
        Ordering::Equal => {}
        ord => return ord,
    }
    let primary = match column {
        SortColumn::Name => compare_ci(&a.name, &b.name),
        SortColumn::Modified => a.modified.cmp(&b.modified),
        SortColumn::Created => a.created.cmp(&b.created),
        SortColumn::Extension => compare_ci(&a.extension, &b.extension),
        SortColumn::Size => a.size.cmp(&b.size),
        SortColumn::Location => {
            let left = a.full_path.parent().unwrap_or(Path::new(""));
            let right = b.full_path.parent().unwrap_or(Path::new(""));
            if left.as_os_str() == right.as_os_str() {
                Ordering::Equal
            } else {
                compare_ci(&left.to_string_lossy(), &right.to_string_lossy())
            }
        }
    };
    let ordered = if ascending {
        primary
    } else {
        primary.reverse()
    };
    if column == SortColumn::Name {
        ordered
    } else {
        ordered.then_with(|| compare_ci(&a.name, &b.name))
    }
}

/// Ordena um vetor de índices sobre `items` (sem mover/clonar os itens).
/// Acima de 20 mil itens usa ordenação paralela (rayon, todos os núcleos).
pub fn sort_indices(items: &[ExplorerItem], indices: &mut [usize], column: SortColumn, ascending: bool) {
    let cmp = |x: &usize, y: &usize| compare_items(&items[*x], &items[*y], column, ascending);
    if indices.len() > 20_000 {
        use rayon::slice::ParallelSliceMut;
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
    pub icon_name: String,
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

pub fn format_integer(value: u64) -> String {
    let s = value.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, &b) in bytes.iter().enumerate() {
        let remaining = bytes.len() - idx;
        if idx > 0 && remaining.is_multiple_of(3) {
            out.push(if crate::i18n::is_en() { ',' } else { '.' });
        }
        out.push(b as char);
    }
    out
}

pub fn format_decimal(value: f64, decimals: usize) -> String {
    let formatted = format!("{value:.decimals$}");
    if let Some((int_part, frac_part)) = formatted.split_once('.') {
        let negative = int_part.starts_with('-');
        let digits = if negative { &int_part[1..] } else { int_part };
        let grouped = digits
            .parse::<u64>()
            .map(format_integer)
            .unwrap_or_else(|_| digits.to_string());
        let sep = if crate::i18n::is_en() { '.' } else { ',' };
        if negative {
            format!("-{grouped}{sep}{frac_part}")
        } else {
            format!("{grouped}{sep}{frac_part}")
        }
    } else {
        formatted
            .parse::<u64>()
            .map(format_integer)
            .unwrap_or(formatted)
    }
}

pub fn format_size(size: u64) -> String {
    format_bytes(size, 1024)
}

pub fn format_operation_bytes(bytes: u64) -> String {
    format_bytes(bytes, 1000)
}

fn format_bytes(bytes: u64, base: u64) -> String {
    let (unit, label, decimals) = if bytes < base {
        return format!("{} B", format_integer(bytes));
    } else if bytes < base.pow(2) {
        (base, "KB", 1)
    } else if bytes < base.pow(3) {
        (base.pow(2), "MB", 1)
    } else {
        (base.pow(3), "GB", 2)
    };
    format!(
        "{} {label}",
        format_decimal(bytes as f64 / unit as f64, decimals)
    )
}

pub fn format_duration(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if days >= 1 {
        format!("{days}d {hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{secs:02}")
    }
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

pub fn system_time_to_local(st: SystemTime) -> ZonedDateTime {
    Timestamp::try_from(st)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(TimeZone::system())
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
