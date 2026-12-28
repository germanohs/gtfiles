//! As permissões editadas pertencem à janela, mesmo que a seleção do Explorador mude.
mod view;

use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;

use kit_rune::prelude::TextEdit;

use super::{GtApp, PropertiesState, PropertyTab, Request};
use crate::app::file_operations::{PermissionBits, PermissionChange, PermissionTarget};
use crate::gui::app::ToastKind;

/// A máscara guarda os bits comuns a todos os itens de cada tipo.
#[derive(Default)]
pub(super) struct Selection {
    targets: Arc<Vec<PermissionTarget>>,
    folders: Option<PermissionBits>,
    files: Option<PermissionBits>,
    uid: Option<u32>,
    gid: Option<u32>,
    user: String,
    group: String,
}

impl Selection {
    pub(super) fn add(&mut self, path: PathBuf, meta: &Metadata) {
        let Some(item) = PermissionTarget::from_metadata(path, meta) else {
            return;
        };
        if self.targets.is_empty() {
            self.uid = Some(meta.uid());
            self.gid = Some(meta.gid());
        } else {
            self.uid = self.uid.filter(|id| *id == meta.uid());
            self.gid = self.gid.filter(|id| *id == meta.gid());
        }
        let mode = meta.mode() & 0o777;
        let common = if meta.is_dir() {
            &mut self.folders
        } else {
            &mut self.files
        };
        let bits = common.get_or_insert(PermissionBits {
            mask: 0o777,
            value: mode,
        });
        bits.mask &= !(bits.value ^ mode);
        bits.value &= bits.mask;
        Arc::make_mut(&mut self.targets).push(item);
    }

    /// Só na leitura dos metadados, nunca durante a montagem da tela.
    pub(super) fn resolve_names(&mut self) {
        fn name(db: &str, id: Option<u32>, prefix: &str) -> String {
            let Some(id) = id else {
                return t!("Vários", "Multiple").into();
            };
            fs::read_to_string(db)
                .ok()
                .and_then(|db| {
                    db.lines().find_map(|line| {
                        let mut fields = line.split(':');
                        let name = fields.next()?;
                        (fields.nth(1)?.parse::<u32>().ok()? == id).then(|| name.to_owned())
                    })
                })
                .unwrap_or_else(|| format!("{prefix} {id}"))
        }
        self.user = name("/etc/passwd", self.uid, "UID");
        self.group = name("/etc/group", self.gid, "GID");
    }
}

pub(super) struct Form {
    folders: Option<PermissionBits>,
    files: Option<PermissionBits>,
    folder: bool,
    changes: PermissionChange,
    octal: TextEdit,
    invalid: bool,
    reviewing: bool,
}

impl Form {
    pub(super) fn new(selection: &Selection) -> Self {
        let mut form = Self {
            files: selection.files,
            folders: selection.folders,
            folder: selection.folders.is_some(),
            changes: PermissionChange::default(),
            octal: TextEdit::default(),
            invalid: false,
            reviewing: false,
        };
        form.sync_octal();
        form
    }

    fn edit(&mut self) -> &mut PermissionBits {
        if self.folder {
            &mut self.changes.folders
        } else {
            &mut self.changes.files
        }
    }

    /// Ao incluir descendentes, não atribuir a eles o modo da pasta pai.
    fn initial(&self) -> PermissionBits {
        if self.changes.recursive {
            return PermissionBits::default();
        }
        if self.folder {
            self.folders
        } else {
            self.files
        }
        .unwrap_or_default()
    }

    fn displayed(&self) -> PermissionBits {
        let initial = self.initial();
        let edited = if self.folder {
            self.changes.folders
        } else {
            self.changes.files
        };
        PermissionBits {
            mask: initial.mask | edited.mask,
            value: edited.apply(initial.value),
        }
    }

    fn toggle(&mut self, bit: u32) {
        let mode = self.displayed();
        let initial = self.initial();
        let known = initial.mask & bit != 0;
        let edit = self.edit();
        let next = !mode.value & bit;
        // Voltar à marca original não deve impor esse valor aos descendentes
        // caso o usuário ative a recursão depois. Um valor misto tem 3 estados.
        if (known && next == initial.value & bit)
            || (!known && mode.mask & bit != 0 && mode.value & bit == 0)
        {
            edit.mask &= !bit;
            edit.value &= !bit;
        } else {
            edit.mask |= bit;
            edit.value = (edit.value & !bit) | next;
        }
        self.sync_octal();
    }

    fn toggle_recursive(&mut self) {
        self.changes.recursive = !self.changes.recursive;
        if !self.changes.recursive && self.files.is_none() {
            self.folder = true;
            self.changes.files = PermissionBits::default();
        }
        self.sync_octal();
    }

    fn set_mode(&mut self, mode: u32) {
        *self.edit() = PermissionBits {
            mask: 0o777,
            value: mode,
        };
        self.sync_octal();
    }

    fn sync_octal(&mut self) {
        let mode = self.displayed();
        if mode.mask == 0o777 {
            self.octal.replace_text(format!("{:03o}", mode.value));
        } else {
            self.octal.replace_text("");
        }
        self.invalid = false;
    }

    fn type_octal(&mut self) {
        let text = self.octal.text.as_str();
        if text.len() == 3
            && text.bytes().all(|b| matches!(b, b'0'..=b'7'))
            && let Ok(value) = u32::from_str_radix(text, 8)
        {
            *self.edit() = PermissionBits { mask: 0o777, value };
            self.invalid = false;
        } else {
            // Um octal incompleto não pode deixar uma regra anterior ativa
            // ao mudar de Arquivos para Pastas ou vice-versa.
            *self.edit() = PermissionBits::default();
            self.invalid = true;
        }
    }

    fn has_changes(&self) -> bool {
        let changed = |rule: PermissionBits, original: Option<PermissionBits>| {
            let old = original.unwrap_or_default();
            rule.mask != 0
                && (self.changes.recursive
                    || rule.mask & (!old.mask | (old.value ^ rule.value)) != 0)
        };
        !self.invalid
            && (changed(self.changes.folders, self.folders)
                || changed(self.changes.files, self.files))
    }

    fn reset(&mut self) {
        self.changes.folders = PermissionBits::default();
        self.changes.files = PermissionBits::default();
        self.sync_octal();
    }
}

impl PropertiesState {
    fn permissions_form(&mut self, id: u64) -> Option<&mut Form> {
        let window = self.window_mut(id)?;
        if window.tab != PropertyTab::Permissions {
            return None;
        }
        window.permissions.as_mut()
    }
}

impl GtApp {
    fn apply_permissions(&mut self, id: u64) {
        let Some(window) = self.properties.window_mut(id) else {
            return;
        };
        let (Some(form), Request::Done(Ok(props))) = (&window.permissions, &window.metadata) else {
            return;
        };
        if window.tab != PropertyTab::Permissions || !form.reviewing || !form.has_changes() {
            return;
        }
        let targets = props.permissions.targets.clone();
        if self.ctrl.start_permissions(targets, form.changes).is_some() {
            self.close_properties(id);
            self.show_ops_panel();
        } else {
            self.toast(self.ctrl.state.status.clone(), ToastKind::Error);
        }
    }
}
