use crate::core::operation_progress::CancelToken;
use crate::core::paths::{RootSet, normalize_lexical, sorted_selection, validate_operation_paths};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use uuid::Uuid;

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

pub struct SevenZipJob {
    pub executable: PathBuf,
    pub working_directory: PathBuf,
    pub args: Vec<String>,
    pub destination: PathBuf,
    temp_dir: Option<PathBuf>,
}

impl SevenZipJob {
    pub fn list_file_path(&self) -> Option<PathBuf> {
        self.temp_dir.as_ref().map(|d| d.join("selection.txt"))
    }

    /// Runs 7-Zip without shell interpretation, polling cancellation and parsing progress percentage.
    pub fn run<F>(&self, cancel: &CancelToken, mut on_progress: Option<F>) -> io::Result<i32>
    where
        F: FnMut(u8),
    {
        let mut cmd = Command::new(&self.executable);
        crate::platform::tools::configure_background_command(&mut cmd);
        cmd.current_dir(&self.working_directory)
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            io::Error::new(
                e.kind(),
                tf!(
                    "Não foi possível iniciar o 7-Zip ({}): {e}",
                    "Could not start 7-Zip ({}): {e}",
                    self.executable.display()
                ),
            )
        })?;

        let mut stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let stderr_thread = std::thread::spawn(move || {
            if let Some(mut se) = stderr {
                let _ = io::copy(&mut se, &mut io::sink());
            }
        });

        // Parse 7-Zip `-bsp1` progress updates (`  42%`) if callback provided.
        if let Some(ref mut out) = stdout {
            let mut buf = [0u8; 512];
            let mut accum = String::new();
            loop {
                if cancel.is_cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stderr_thread.join();
                    return Ok(255);
                }
                match out.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(ref mut cb) = on_progress {
                            accum.push_str(&String::from_utf8_lossy(&buf[..n]));
                            while let Some(pct_idx) = accum.find('%') {
                                let prefix = accum[..pct_idx].trim_end();
                                let start = prefix
                                    .rfind(|c: char| !c.is_ascii_digit())
                                    .map_or(0, |i| i + 1);
                                if let Ok(val) = prefix[start..].parse::<u8>() {
                                    cb(val.min(100));
                                }
                                accum.drain(..=pct_idx);
                            }
                            if accum.len() > 256 {
                                accum.clear();
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }

        let status = child.wait()?;
        let _ = stderr_thread.join();
        if cancel.is_cancelled() {
            return Ok(255);
        }
        Ok(status.code().unwrap_or(2))
    }
}

impl Drop for SevenZipJob {
    fn drop(&mut self) {
        if let Some(ref dir) = self.temp_dir {
            let _ = fs::remove_file(dir.join("selection.txt"));
            let _ = fs::remove_dir(dir); // Only our unique job directory, and only if empty.
        }
    }
}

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
        Ok(normalize_compression_selection(selection)?.suggest_path(format))
    }

    pub fn prepare_extraction(
        archive: &Path,
        named_folder: bool,
        executable: Option<PathBuf>,
        password: Option<&str>,
    ) -> io::Result<SevenZipJob> {
        let executable = match executable {
            Some(e) => e,
            None => Self::find_executable()?,
        };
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

        if let Ok(dest_meta) = fs::symlink_metadata(&destination) {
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

        let mut args = vec![
            "x".to_string(),
            "-aou".to_string(),
            "-mmt=on".to_string(),
            "-spd".to_string(),
            "-bsp1".to_string(),
            "-y".to_string(),
            format!("-o{}", destination.display()),
        ];
        if let Some(pwd) = password {
            args.push(format!("-p{pwd}"));
        } else {
            // Non-interactive empty password avoids hanging stdin on password-protected archives.
            args.push("-p".to_string());
        }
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
        let executable = match executable {
            Some(e) => e,
            None => Self::find_executable()?,
        };
        let selection = normalize_compression_selection(selection)?;

        let destination = if let Some(ref custom) = options.archive_name {
            let trimmed = custom.trim();
            if !crate::core::paths::is_valid_entry_name(trimmed) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    t!(
                        "Nome de arquivo compactado inválido.",
                        "Invalid archive file name."
                    ),
                ));
            }
            let ext = options.format.extension();
            let file_name = if trimmed.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
                trimmed.to_string()
            } else {
                format!("{trimmed}.{ext}")
            };
            let path = selection.common.join(file_name);
            // O 7-Zip acrescentaria a seleção dentro do arquivo que já existe.
            if fs::symlink_metadata(&path).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    tf!(
                        "Já existe um item chamado {}.",
                        "An item named {} already exists.",
                        path.display()
                    ),
                ));
            }
            path
        } else {
            selection.suggest_path(options.format)
        };
        let CompressionSelection { common, paths, .. } = selection;

        let temp_dir = env::temp_dir().join(format!("GTFiles-7zip-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&temp_dir)?;
        let list_file = temp_dir.join("selection.txt");

        let mut list_content = String::new();
        for p in &paths {
            let rel = p.strip_prefix(&common).unwrap_or(p);
            list_content.push_str("./");
            list_content.push_str(&rel.to_string_lossy());
            list_content.push('\n');
        }
        if let Err(err) = fs::write(&list_file, list_content.as_bytes()) {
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
        if let Some(ref pwd) = options.password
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
            working_directory: common,
            args,
            destination,
            temp_dir: Some(temp_dir),
        })
    }
}

struct CompressionSelection {
    common: PathBuf,
    paths: Vec<PathBuf>,
    single_dir: bool,
}

impl CompressionSelection {
    fn suggest_path(&self, format: CompressionFormat) -> PathBuf {
        let base = match self.paths.as_slice() {
            [path] if self.single_dir => path.file_name(),
            [path] => path.file_stem(),
            _ => self.common.file_name(),
        };
        let clean = safe_name(&base.unwrap_or_default().to_string_lossy());
        let ext = format.extension();
        let mut destination = self.common.join(format!("{clean}.{ext}"));
        let mut index = 2u32;
        while fs::symlink_metadata(&destination).is_ok() {
            destination = self.common.join(format!("{clean} ({index}).{ext}"));
            index += 1;
        }
        destination
    }
}

fn normalize_compression_selection(selection: &[PathBuf]) -> io::Result<CompressionSelection> {
    validate_operation_paths(selection, None)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let mut paths = Vec::new();
    let mut dirs = RootSet::default();
    let mut seen = std::collections::HashSet::new();
    let mut single_dir = false;
    for path in sorted_selection(selection) {
        if dirs.covers(&path) || !seen.insert(path.clone()) {
            continue;
        }
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            dirs.insert(&path);
            single_dir = true;
        }
        paths.push(path);
    }

    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            t!(
                "Selecione os arquivos ou pastas que deseja compactar.",
                "Select the files or folders you want to compress."
            ),
        ));
    }

    let mut common = paths[0]
        .parent()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                t!(
                    "Selecione uma pasta dentro do sistema de arquivos para compactar.",
                    "Select a folder inside the file system to compress."
                ),
            )
        })?
        .to_path_buf();

    for path in &paths {
        while !path.starts_with(&common) {
            common = common
                .parent()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        t!(
                            "Não foi possível determinar uma pasta comum para compactar a seleção.",
                            "Could not determine a common folder to compress the selection."
                        ),
                    )
                })?
                .to_path_buf();
        }
    }

    Ok(CompressionSelection {
        common,
        single_dir: paths.len() == 1 && single_dir,
        paths,
    })
}

fn safe_name(name: &str) -> String {
    let trimmed = name.trim_end_matches(['.', ' ']).replace(['/', '\0'], "_");
    if trimmed.trim().is_empty() {
        t!("Arquivos", "Files").to_string()
    } else {
        trimmed
    }
}
