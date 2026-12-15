//! Caminhos por usuário e comparação de nomes em volumes do macOS.
use crate::core::models::Place;
use objc2_foundation::{NSString, NSStringCompareOptions};
use std::ffi::{CString, OsStr, OsString};
use std::path::{Path, PathBuf};

pub fn fallback_root() -> PathBuf {
    PathBuf::from("/")
}

/// Impede que a operação recursiva atravesse a raiz de uma unidade montada.
pub(crate) fn is_volume_root(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let volumes = Path::new("/Volumes");
    if path.as_os_str().eq_ignore_ascii_case(volumes.as_os_str())
        || path
            .parent()
            .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(volumes.as_os_str()))
    {
        return true;
    }
    // Também há montagens fora de /Volumes.
    std::fs::symlink_metadata(path).is_ok_and(|m| {
        m.is_dir()
            && path
                .parent()
                .and_then(|p| std::fs::metadata(p).ok())
                .is_some_and(|parent| parent.dev() != m.dev())
    })
}

pub fn home_dir() -> PathBuf {
    std::env::home_dir()
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(fallback_root)
}

pub fn settings_path() -> PathBuf {
    home_dir().join("Library/Application Support/GTFiles/settings.json")
}

pub fn error_log_path() -> PathBuf {
    home_dir().join("Library/Logs/GTFiles/last-error.log")
}

pub fn default_places() -> Vec<Place> {
    let home = home_dir();
    [
        (t!("Início", "Home"), home.clone(), "user-home-symbolic"),
        (
            t!("Mesa", "Desktop"),
            home.join("Desktop"),
            "user-desktop-symbolic",
        ),
        (
            t!("Documentos", "Documents"),
            home.join("Documents"),
            "folder-documents-symbolic",
        ),
        (
            "Downloads",
            home.join("Downloads"),
            "folder-download-symbolic",
        ),
        (
            t!("Aplicativos", "Applications"),
            PathBuf::from("/Applications"),
            "applications-other-symbolic",
        ),
    ]
    .into_iter()
    .map(|(name, path, icon)| Place {
        name: name.to_owned(),
        path,
        icon_name: icon.to_owned(),
    })
    .collect()
}

pub fn uri_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn path_from_uri(decoded: &str) -> PathBuf {
    PathBuf::from(decoded)
}

/// A validação do destino recusa links. Só resolvemos os três aliases conhecidos
/// do sistema quando apontam ao destino esperado e o caminho passa por eles.
/// Se o link em si foi selecionado, não redirecionar a operação à pasta real.
pub(crate) fn normalize_system_aliases(path: PathBuf) -> PathBuf {
    let Some(name @ ("tmp" | "var" | "etc")) = path
        .components()
        .nth(1)
        .and_then(|c| c.as_os_str().to_str())
    else {
        return path;
    };
    let alias = Path::new("/").join(name);
    if let Ok(rest) = path.strip_prefix(&alias)
        && !rest.as_os_str().is_empty()
        && let Ok(link) = std::fs::read_link(alias)
    {
        let expected = Path::new("/private").join(name);
        if Path::new("/").join(link) == expected {
            return expected.join(rest);
        }
    }
    path
}

fn case_sensitive(directory: &Path) -> bool {
    let Ok(path) = CString::new(directory.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: path é uma string C válida e o sistema não retém o ponteiro.
    unsafe { libc::pathconf(path.as_ptr(), libc::_PC_CASE_SENSITIVE) > 0 }
}

fn canonical_name(name: &OsStr, match_case: bool) -> OsString {
    if name.as_encoded_bytes().is_ascii() {
        return if match_case {
            name.to_owned()
        } else {
            name.to_ascii_lowercase()
        };
    }
    let Some(text) = name.to_str() else {
        return name.to_owned();
    };
    objc2::rc::autoreleasepool(|_| {
        let mut s = NSString::from_str(text);
        if !match_case {
            s = s.stringByFoldingWithOptions_locale(
                NSStringCompareOptions::CaseInsensitiveSearch,
                None,
            );
        }
        OsString::from(s.precomposedStringWithCanonicalMapping().to_string())
    })
}

/// As reservas de uma operação usam a mesma pasta de destino. Ela pode pertencer
/// a um volume sensível a maiúsculas, mesmo se o volume de inicialização não for.
pub fn name_key(path: &Path) -> PathBuf {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return path.to_owned();
    };
    parent.join(canonical_name(name, case_sensitive(parent)))
}

/// Primeiro compara os componentes sem consultar o disco. Se a diferença for só
/// de caixa ou composição Unicode, o próprio sistema decide se é o mesmo item.
pub fn path_within(path: &Path, parent: &Path) -> bool {
    if path.starts_with(parent) {
        return true;
    }
    let mut parts = path.components();
    for expected in parent.components() {
        let Some(actual) = parts.next() else {
            return false;
        };
        let (a, b) = (actual.as_os_str(), expected.as_os_str());
        if a == b {
            continue;
        }
        if a.as_encoded_bytes().is_ascii() && b.as_encoded_bytes().is_ascii() {
            if !a.eq_ignore_ascii_case(b) {
                return false;
            }
        } else if canonical_name(a, false) != canonical_name(b, false) {
            return false;
        }
    }
    let prefix: PathBuf = path
        .components()
        .take(parent.components().count())
        .collect();
    super::fs_ops::same_path(parent, &prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_only_expand_as_ancestors() {
        let normalize = crate::core::paths::normalize_lexical;
        for alias in ["/tmp", "/var", "/etc"] {
            let path = Path::new(alias);
            assert_eq!(normalize(path), path);
            if let Ok(link) = std::fs::read_link(path)
                && Path::new("/").join(link) == Path::new("/private").join(&alias[1..])
            {
                assert_eq!(
                    normalize(&path.join("pasta/item")),
                    Path::new("/private").join(&alias[1..]).join("pasta/item")
                );
            }
        }
        assert_eq!(normalize(Path::new("/tmp2/x")), Path::new("/tmp2/x"));
    }

    #[test]
    fn names_respect_volume_case_and_unicode_equivalence() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("Pasta");
        let second = root.path().join("pasta");
        std::fs::create_dir(&first).unwrap();
        assert_eq!(name_key(&first) == name_key(&second), second.exists());
        assert_eq!(path_within(&second.join("item"), &first), second.exists());
        assert!(!path_within(&root.path().join("Pastas/item"), &first));
        assert_eq!(
            name_key(&first.join("ação")),
            name_key(&first.join("ac\u{327}a\u{303}o"))
        );
    }
}
