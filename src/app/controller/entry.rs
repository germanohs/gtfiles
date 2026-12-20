//! Edições de um único nome. A construção só valida e fixa os caminhos.
//! A interface executa a edição e a sua inversa em segundo plano.
use super::ExplorerController;
use crate::app::file_operations::safe_rename;
use crate::core::paths::is_valid_entry_name;
#[cfg(any(feature = "gui", test))]
use crate::platform::fs_ops::is_link_or_reparse;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub(crate) enum EntryEdit {
    Folder(PathBuf),
    File(PathBuf),
    Rename { from: PathBuf, to: PathBuf },
}

impl EntryEdit {
    pub(crate) fn create(parent: &Path, name: &str, folder: bool) -> Result<Self, String> {
        let name = name.trim();
        if !is_valid_entry_name(name) {
            return Err(if folder {
                t!("Nome de pasta inválido.", "Invalid folder name.")
            } else {
                t!("Nome de arquivo inválido.", "Invalid file name.")
            }
            .to_string());
        }
        let target = parent.join(name);
        Ok(if folder {
            Self::Folder(target)
        } else {
            Self::File(target)
        })
    }

    pub(crate) fn rename(source: &Path, name: &str) -> Result<Self, String> {
        let name = name.trim();
        if !is_valid_entry_name(name) {
            return Err(t!("Nome inválido.", "Invalid name.").into());
        }
        let parent = source.parent().ok_or_else(|| {
            t!(
                "Não foi possível determinar a pasta pai.",
                "Could not determine the parent folder."
            )
            .to_string()
        })?;
        Ok(Self::Rename {
            from: source.to_owned(),
            to: parent.join(name),
        })
    }

    pub(crate) fn target(&self) -> &Path {
        match self {
            Self::Folder(p) | Self::File(p) | Self::Rename { to: p, .. } => p,
        }
    }

    pub(crate) fn unchanged(&self) -> bool {
        matches!(self, Self::Rename {from, to} if from == to)
    }

    pub(crate) fn apply(&self) -> Result<(), String> {
        match self {
            Self::Folder(path) => fs::create_dir(path).map_err(|err| {
                if err.kind() == io::ErrorKind::AlreadyExists {
                    return t!(
                        "Já existe um item com esse nome.",
                        "An item with that name already exists."
                    )
                    .to_string();
                }
                tf!(
                    "Não foi possível criar a pasta: {err}",
                    "Could not create the folder: {err}"
                )
            }),
            Self::File(path) => fs::File::create_new(path).map(drop).map_err(|err| {
                tf!(
                    "Não foi possível criar o arquivo: {err}",
                    "Could not create the file: {err}"
                )
            }),
            Self::Rename { from, to } => safe_rename(from, to)
                .map_err(|err| tf!("Falha ao renomear: {err}", "Failed to rename: {err}")),
        }
    }

    #[cfg(any(feature = "gui", test))]
    pub(crate) fn revert(&self) -> Result<(), String> {
        match self {
            Self::Rename { from, to } => safe_rename(to, from).map_err(|e| e.to_string()),
            Self::Folder(path) => fs::remove_dir(path).map_err(|e| {
                if e.kind() == io::ErrorKind::DirectoryNotEmpty {
                    t!("a pasta já não está vazia", "the folder is no longer empty").to_string()
                } else {
                    e.to_string()
                }
            }),
            Self::File(path) => {
                let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
                if !meta.is_file() || is_link_or_reparse(&meta) {
                    return Err(t!(
                        "o item não é mais um arquivo regular",
                        "the item is no longer a regular file"
                    )
                    .into());
                }
                if meta.len() != 0 {
                    return Err(
                        t!("o arquivo já tem conteúdo", "the file already has content").into(),
                    );
                }
                fs::remove_file(path).map_err(|e| e.to_string())
            }
        }
    }

    pub(crate) fn status(&self) -> String {
        let name = self
            .target()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        match self {
            Self::Folder(_) => tf!("Pasta criada: {name}", "Folder created: {name}"),
            Self::File(_) => tf!("Arquivo criado: {name}", "File created: {name}"),
            Self::Rename { .. } => tf!("Renomeado para {name}", "Renamed to {name}"),
        }
    }
}

// Mantém a API síncrona para clientes sem interface.
impl ExplorerController {
    pub fn create_folder(&mut self, name: &str) -> Result<PathBuf, String> {
        self.apply_entry(EntryEdit::create(
            &self.state.active_tab().current_path,
            name,
            true,
        )?)
    }

    pub fn create_file(&mut self, name: &str) -> Result<PathBuf, String> {
        self.apply_entry(EntryEdit::create(
            &self.state.active_tab().current_path,
            name,
            false,
        )?)
    }

    pub fn rename_item(&mut self, source: &Path, new_name: &str) -> Result<PathBuf, String> {
        self.apply_entry(EntryEdit::rename(source, new_name)?)
    }

    fn apply_entry(&mut self, edit: EntryEdit) -> Result<PathBuf, String> {
        if !edit.unchanged() {
            edit.apply()?;
            self.state.status = edit.status();
            self.reload();
        }
        Ok(edit.target().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_have_fixed_targets_and_do_not_replace_existing_entries() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("a");
        let created = EntryEdit::create(dir.path(), " a ", false).unwrap();
        created.apply().unwrap();
        assert!(created.apply().is_err());
        let renamed = EntryEdit::rename(&original, "b").unwrap();
        renamed.apply().unwrap();
        fs::write(&original, b"outro").unwrap();
        assert!(renamed.revert().is_err());
        assert_eq!(fs::read(&original).unwrap(), b"outro");
        fs::remove_file(&original).unwrap();
        renamed.revert().unwrap();
        fs::write(&original, b"agora tem dados").unwrap();
        assert!(created.revert().is_err());
        assert!(original.exists());
        assert!(EntryEdit::create(dir.path(), "..", true).is_err());
        assert!(EntryEdit::rename(&original, "../b").is_err());
    }

    #[test]
    fn undo_only_removes_an_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        let folder = EntryEdit::create(dir.path(), "pasta", true).unwrap();
        folder.apply().unwrap();
        let file = EntryEdit::create(folder.target(), "vazio", false).unwrap();
        file.apply().unwrap();
        assert!(folder.revert().is_err());
        file.revert().unwrap();
        folder.revert().unwrap();
        assert!(!folder.target().exists());
    }

    #[cfg(unix)]
    #[test]
    fn undo_rejects_a_symlink_to_an_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = EntryEdit::create(dir.path(), "first", false).unwrap();
        file.apply().unwrap();
        let other = dir.path().join("second");
        fs::rename(file.target(), &other).unwrap();
        std::os::unix::fs::symlink(&other, file.target()).unwrap();
        assert!(file.revert().is_err());
        assert!(file.target().is_symlink());
        assert!(other.exists());
    }
}
