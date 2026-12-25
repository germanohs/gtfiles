//! Tipos comuns aos módulos de cada sistema.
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
}

impl StorageVolume {
    pub fn is_mounted(&self) -> bool {
        self.mount_point.is_some()
    }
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

/// Nível de acesso de um usuário (letra da ACL do usershare).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareAccess {
    /// Sem entrada na ACL.
    None,
    Read,
    Full,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserShare {
    pub name: String,
    pub path: PathBuf,
    pub comment: String,
    /// (principal sem o domínio, acesso). "Everyone" = todos.
    pub acl: Vec<(String, ShareAccess)>,
    pub guest_ok: bool,
}

/// Uma pasta que precisa de permissão extra para "outros" (convidados e outros usuários).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionIssue {
    pub path: PathBuf,
    /// Bits que faltam para "outros" (0o1 = entrar, 0o4 = ler).
    pub missing: u32,
    pub owned_by_me: bool,
}

/// Espaço da partição que contém `path`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Capacidade do sistema de arquivos.
    pub total: u64,
    /// Livre no total (inclui a reserva do root).
    pub free: u64,
    /// Livre para usuários comuns.
    pub available: u64,
}

impl DiskSpace {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}
