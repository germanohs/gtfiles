//! Compartilhamento Samba: só existe no Linux.
use std::path::{Path, PathBuf};

/// Não existe aqui: a interface nem mostra a aba "Compartilhar".
pub const AVAILABLE: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareAccess {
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
    pub acl: Vec<(String, ShareAccess)>,
    pub guest_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionIssue {
    pub path: PathBuf,
    pub missing: u32,
    pub owned_by_me: bool,
}

fn na() -> &'static str {
    t!("Compartilhamento Samba disponível só no Linux.", "Samba sharing is only available on Linux.")
}

pub fn validate_share_name(_: &str) -> Result<(), String> { Err(na().into()) }
pub fn share_for_path(_: &Path) -> Result<Option<UserShare>, String> { Err(na().into()) }
pub fn apply_share(_: &UserShare, _: Option<&str>) -> Result<(), String> { Err(na().into()) }
pub fn remove_share(_: &str) -> Result<(), String> { Err(na().into()) }
pub fn local_users() -> Vec<String> { Vec::new() }
pub fn current_user() -> String { String::new() }
pub fn permission_issues(_: &Path) -> Vec<PermissionIssue> { Vec::new() }
pub fn fix_permissions(_: &[PermissionIssue]) -> Result<(), String> { Err(na().into()) }
pub fn set_samba_password(_: &str, _: &str) -> Result<(), String> { Err(na().into()) }
pub fn share_addresses(_: &str) -> Vec<(String, String)> { Vec::new() }
pub fn setup_problems() -> Vec<String> { Vec::new() }
pub fn run_setup() -> Result<(), String> { Err(na().into()) }
pub fn samba_status() -> Vec<(String, String, bool)> { Vec::new() }
pub fn samba_connections() -> Result<String, String> { Err(na().into()) }
