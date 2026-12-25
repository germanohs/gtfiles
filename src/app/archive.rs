//! Extração e compactação pelo 7-Zip instalado no sistema.
mod job;
mod selection;

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use self::job::LIST_FILE;
pub use self::job::SevenZipJob;
use self::selection::CompressionSelection;
use crate::core::paths::normalize_lexical;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveAction {
    ExtractHere,
    ExtractToFolder,
    Compress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionFormat {
    SevenZ,
    Zip,
    Tar,
    Gzip,
    Xz,
}

impl CompressionFormat {
    pub fn extension(self) -> &'static str {
        match self {
            CompressionFormat::SevenZ => "7z",
            CompressionFormat::Zip => "zip",
            CompressionFormat::Tar => "tar",
            CompressionFormat::Gzip => "gz",
            CompressionFormat::Xz => "xz",
        }
    }

    pub fn seven_zip_type_arg(self) -> &'static str {
        match self {
            CompressionFormat::SevenZ => "-t7z",
            CompressionFormat::Zip => "-tzip",
            CompressionFormat::Tar => "-ttar",
            CompressionFormat::Gzip => "-tgzip",
            CompressionFormat::Xz => "-txz",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompressionOptions {
    pub format: CompressionFormat,
    /// Compression level: 0 (store), 1, 3, 5 (normal), 7, 9 (ultra).
    pub level: u8,
    pub password: Option<String>,
    pub encrypt_headers: bool,
    pub archive_name: Option<String>,
}

impl Default for CompressionOptions {
    fn default() -> Self {
        Self {
            format: CompressionFormat::SevenZ,
            level: 5,
            password: None,
            encrypt_headers: false,
            archive_name: None,
        }
    }
}

const ARCHIVE_EXTENSIONS: &[&str] = &[
    "7z", "zip", "rar", "tar", "gz", "gzip", "bz2", "bzip2", "xz", "tgz", "tbz", "tbz2", "txz",
    "zst", "cab", "iso", "wim", "esd", "arj", "lzma", "lz4", "001",
];

pub struct SevenZipIntegration;

impl SevenZipIntegration {
    pub fn is_archive(path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let lower = ext.to_ascii_lowercase();
        ARCHIVE_EXTENSIONS.contains(&lower.as_str())
    }

    pub fn find_executable() -> io::Result<PathBuf> {
        crate::platform::tools::find_7zip_executable()
    }

    pub fn archive_folder_name(archive: &Path) -> String {
        let name = archive
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lower = name.to_ascii_lowercase();
        for suffix in [
            ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".7z.001", ".zip.001",
        ] {
            if lower.ends_with(suffix) {
                return safe_name(&name[..name.len() - suffix.len()]);
            }
        }
        let stem = archive
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(name);
        safe_name(&stem)
    }

    pub fn suggest_archive_path(
        selection: &[PathBuf],
        format: CompressionFormat,
    ) -> io::Result<PathBuf> {
        Ok(CompressionSelection::normalize(selection)?.suggest_path(format))
    }

    pub fn prepare_extraction(
        archive: &Path,
        named_folder: bool,
        executable: Option<PathBuf>,
        password: Option<&str>,
    ) -> io::Result<SevenZipJob> {
        let executable = executable.map_or_else(Self::find_executable, Ok)?;
        let archive = normalize_lexical(archive);
        let meta = fs::symlink_metadata(&archive)?;
        if !Self::is_archive(&archive) || meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Selecione um arquivo compactado compatível com o 7-Zip.",
                    "Select a compressed file supported by 7-Zip."
                ),
            ));
        }
        let parent = archive.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Pasta pai do arquivo inválida.",
                    "Invalid parent folder for the file."
                ),
            )
        })?;
        let destination = if named_folder {
            parent.join(Self::archive_folder_name(&archive))
        } else {
            parent.to_path_buf()
        };
        check_extraction_folder(&destination)?;

        let mut args = ["x", "-aou", "-mmt=on", "-spd", "-bsp1", "-y"]
            .map(String::from)
            .to_vec();
        args.push(format!("-o{}", destination.display()));
        // Non-interactive empty password avoids hanging stdin on password-protected archives.
        args.push(format!("-p{}", password.unwrap_or_default()));
        args.push("--".to_string());
        args.push(archive.to_string_lossy().into_owned());

        Ok(SevenZipJob {
            executable,
            working_directory: parent.to_path_buf(),
            args,
            destination,
            temp_dir: None,
        })
    }

    pub fn prepare_compression(
        selection: &[PathBuf],
        executable: Option<PathBuf>,
        options: &CompressionOptions,
    ) -> io::Result<SevenZipJob> {
        let executable = executable.map_or_else(Self::find_executable, Ok)?;
        let selection = CompressionSelection::normalize(selection)?;
        let destination = selection.destination(options)?;

        let temp_dir = env::temp_dir().join(format!("GTFiles-7zip-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&temp_dir)?;
        let list_file = temp_dir.join(LIST_FILE);
        if let Err(err) = fs::write(&list_file, selection.list()) {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(err);
        }

        let mut args = vec![
            "a".to_string(),
            options.format.seven_zip_type_arg().to_string(),
            format!("-mx={}", options.level.min(9)),
            "-mmt=on".to_string(),
            "-scsUTF-8".to_string(),
            "-spd".to_string(),
            "-bsp1".to_string(),
            "-y".to_string(),
        ];
        if let Some(pwd) = &options.password
            && !pwd.is_empty()
        {
            args.push(format!("-p{pwd}"));
            if options.encrypt_headers && options.format == CompressionFormat::SevenZ {
                args.push("-mhe=on".to_string());
            }
        }
        args.push(format!("-i@{}", list_file.display()));
        args.push("--".to_string());
        args.push(destination.to_string_lossy().into_owned());

        Ok(SevenZipJob {
            executable,
            working_directory: selection.common,
            args,
            destination,
            temp_dir: Some(temp_dir),
        })
    }
}

/// A extração cria a pasta ou usa uma que já existe, nunca um link nem um arquivo com o mesmo nome.
fn check_extraction_folder(destination: &Path) -> io::Result<()> {
    if let Ok(dest_meta) = fs::symlink_metadata(destination) {
        if dest_meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "A pasta de destino é um link simbólico. Escolha uma pasta normal para extrair.",
                    "The destination folder is a symbolic link. Choose a regular folder to extract to."
                ),
            ));
        }
        if !dest_meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                tf!(
                    "Já existe um arquivo com o nome da pasta de destino: {}",
                    "A file with the destination folder's name already exists: {}",
                    destination.display()
                ),
            ));
        }
    }
    Ok(())
}

fn safe_name(name: &str) -> String {
    let trimmed = name.trim_end_matches(['.', ' ']).replace(['/', '\0'], "_");
    if trimmed.trim().is_empty() {
        t!("Arquivos", "Files").to_string()
    } else {
        trimmed
    }
}
