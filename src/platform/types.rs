use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageVolume {
    pub display_name: String,
    pub short_label: String,
    pub device_path: Option<PathBuf>,
    pub parent_disk: Option<PathBuf>,
    pub mount_point: Option<PathBuf>,
    pub fs_type: String,
    pub size_bytes: u64,
    pub is_removable: bool,
    pub is_system_root: bool,
    pub is_encrypted: bool,
    pub tooltip: String,
    pub icon_name: String,
}

impl StorageVolume {
    pub fn is_mounted(&self) -> bool {
        self.mount_point.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct MountedVolume {
    pub name: String,
    pub mount_point: PathBuf,
    pub fs_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub exec: String,
}

#[derive(Debug)]
pub enum PdfExtractError {
    Cancelled,
    NotSupported(String),
    Io(std::io::Error),
}
