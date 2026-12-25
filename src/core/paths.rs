//! Regras de caminho: nomes válidos, seleção sem repetição, nomes livres e lista de URIs.
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub use crate::platform::paths::fallback_root;
use crate::platform::paths::{name_key, path_from_uri, path_within, uri_path};

pub(crate) fn is_valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', '\0'])
        && (!cfg!(windows) || !name.contains(':'))
}

const URI_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']');

/// Returns true if `path` represents a filesystem root (`/` on Unix, `C:\` or `\\srv\share` on Windows).
pub fn is_filesystem_root(path: &Path) -> bool {
    let norm = normalize_lexical(path);
    if norm == Path::new("/") {
        return true;
    }
    #[cfg(target_os = "macos")]
    if crate::platform::paths::is_volume_root(&norm) {
        return true;
    }
    is_root_components(&norm)
}

/// Um pacote de aplicativo costuma ter links internos essenciais à sua execução.
pub(crate) fn is_application_bundle(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        && path.join("Contents/Info.plist").is_file()
}

pub(crate) fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| fallback_root())
            .join(path)
    }
}

pub fn normalize_lexical(path: &Path) -> PathBuf {
    let abs: std::borrow::Cow<'_, Path> = if path.is_absolute() {
        std::borrow::Cow::Borrowed(path)
    } else {
        std::borrow::Cow::Owned(
            std::env::current_dir()
                .unwrap_or_else(|_| fallback_root())
                .join(path),
        )
    };
    let mut out = PathBuf::with_capacity(abs.as_os_str().len());
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                // Never pop past the root directory or drive prefix.
                if !is_root_components(&out) {
                    out.pop();
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    #[cfg(target_os = "macos")]
    let out = crate::platform::paths::normalize_system_aliases(out);
    if out.as_os_str().is_empty() {
        fallback_root()
    } else {
        out
    }
}

fn is_root_components(path: &Path) -> bool {
    let mut comps = path.components();
    matches!(
        (comps.next(), comps.next(), comps.next()),
        (Some(Component::RootDir), None, None)
            | (Some(Component::Prefix(_)), Some(Component::RootDir), None)
            | (Some(Component::Prefix(_)), None, None)
    )
}

pub fn is_same_or_child(path: &Path, parent: &Path) -> bool {
    path_within(&normalize_lexical(path), &normalize_lexical(parent))
}

/// Uma entrada vazia viraria a pasta de trabalho ao resolver caminhos relativos.
/// Valide a seleção inteira antes da primeira renomeação ou escrita.
pub(crate) fn validate_operation_paths(
    paths: &[PathBuf],
    destination: Option<&Path>,
) -> Result<(), &'static str> {
    if paths.iter().any(|path| path.as_os_str().is_empty()) {
        return Err(t!(
            "A seleção contém um caminho vazio.",
            "The selection contains an empty path."
        ));
    }
    if destination.is_some_and(|path| path.as_os_str().is_empty()) {
        return Err(t!(
            "O caminho de destino está vazio.",
            "The destination path is empty."
        ));
    }
    Ok(())
}

/// Caminhos já normalizados. Consultar os ancestrais evita comparar cada item
/// com todos os demais quando a seleção tem milhares de arquivos irmãos.
#[derive(Default)]
pub(crate) struct RootSet(HashSet<PathBuf>);

impl RootSet {
    pub(crate) fn insert(&mut self, path: &Path) {
        #[cfg(windows)]
        let key = PathBuf::from(path.to_string_lossy().to_ascii_lowercase());
        #[cfg(not(windows))]
        let key = path.to_owned();
        self.0.insert(key);
    }

    pub(crate) fn covers(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return false;
        }
        #[cfg(target_os = "linux")]
        if self.0.len() == 1 {
            return path.starts_with(self.0.iter().next().unwrap());
        }
        // No macOS a equivalência de nomes depende do volume e da composição Unicode.
        #[cfg(target_os = "macos")]
        {
            self.0.iter().any(|root| path_within(path, root))
        }
        #[cfg(not(target_os = "macos"))]
        {
            #[cfg(windows)]
            let path = PathBuf::from(path.to_string_lossy().to_ascii_lowercase());
            path.ancestors().any(|ancestor| self.0.contains(ancestor))
        }
    }
}

pub(crate) fn sorted_selection(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths: Vec<_> = paths.iter().map(|p| normalize_lexical(p)).collect();
    // Ordem estável: a primeira origem tem prioridade em colisões de nomes.
    paths.sort_by_key(|p| p.as_os_str().len());
    paths
}

pub(crate) fn indexed_roots(paths: &[PathBuf]) -> (Vec<PathBuf>, RootSet) {
    let mut paths = sorted_selection(paths);
    let mut roots = RootSet::default();
    paths.retain(|p| {
        if roots.covers(p) {
            return false;
        }
        roots.insert(p);
        true
    });
    (paths, roots)
}

pub fn normalize_roots(paths: &[PathBuf]) -> Vec<PathBuf> {
    indexed_roots(paths).0
}

/// Um nome livre para `path`: que não existe no disco nem em `reserved`, a lista de nomes já
/// tomados pela operação (guardados na forma de `name_key`). O nome devolvido entra na lista.
pub fn unique_path(path: &Path, is_directory: bool, reserved: &mut HashSet<PathBuf>) -> PathBuf {
    if fs::symlink_metadata(path).is_err() && reserved.insert(name_key(path)) {
        return path.to_owned();
    }
    let fallback;
    let parent = match path.parent() {
        Some(p) => p,
        None => {
            fallback = fallback_root();
            fallback.as_path()
        }
    };
    let (stem, ext) = if is_directory {
        (
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            String::new(),
        )
    } else {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match path.extension().and_then(|e| e.to_str()) {
            Some(e) if !e.is_empty() && name.len() > e.len() + 1 => {
                let s = &name[..name.len() - e.len() - 1];
                (s.to_string(), format!(".{e}"))
            }
            _ => (name, String::new()),
        }
    };

    let mut index = 2u32;
    loop {
        let candidate = parent.join(format!("{stem} ({index}){ext}"));
        if fs::symlink_metadata(&candidate).is_err() && reserved.insert(name_key(&candidate)) {
            return candidate;
        }
        index += 1;
    }
}

/// Checks if a paste/drop into `target` would collide with any existing item (including symlinks).
pub fn detect_paste_conflicts(paths: &[PathBuf], target: &Path) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut conflicts = Vec::new();
    for p in paths {
        let full = normalize_lexical(p);
        if let Some(name) = full.file_name()
            && fs::symlink_metadata(target.join(name)).is_ok()
        {
            let name = name.to_string_lossy().into_owned();
            if seen.insert(name.clone()) {
                conflicts.push(name);
            }
        }
    }
    conflicts
}

/// Encodes paths as RFC 2483 `text/uri-list` (`file://...`).
pub fn paths_to_uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for path in paths {
        out.push_str(&path_to_file_uri(path));
        out.push_str("\r\n");
    }
    out
}

pub fn path_to_file_uri(path: &Path) -> String {
    let normalized = uri_path(path);
    let encoded = utf8_percent_encode(&normalized, URI_ENCODE_SET);
    format!("file://{encoded}")
}

/// Parses `text/uri-list` or `x-special/gnome-copied-files` payload into local `PathBuf`s.
pub fn parse_uri_list(raw: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "copy" || trimmed == "cut" {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file://") {
            let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
            if let Ok(decoded) = percent_decode_str(path_part).decode_utf8()
                && !decoded.is_empty()
            {
                paths.push(path_from_uri(&decoded));
            }
        }
    }
    paths
}

/// Expands `~`, `$VAR` (Unix), and `%VAR%` (Windows) environment variables in an address bar path.
pub fn expand_user_path_with_home(raw: &str, home: &Path) -> PathBuf {
    expand_address(raw, home, Path::new(""))
}

pub fn expand_address(raw: &str, home: &Path, base: &Path) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        return home.join(rest);
    }

    let mut expanded = String::with_capacity(trimmed.len());
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' {
            let mut var_name = String::new();
            while let Some(&next) = chars.peek() {
                if next.is_ascii_alphanumeric() || next == '_' {
                    var_name.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            if !var_name.is_empty() {
                if let Ok(val) = std::env::var(&var_name) {
                    expanded.push_str(&val);
                } else {
                    expanded.push('$');
                    expanded.push_str(&var_name);
                }
            } else {
                expanded.push('$');
            }
        } else if c == '%' {
            let mut var_name = String::new();
            let mut closed = false;
            while let Some(&next) = chars.peek() {
                if next == '%' {
                    chars.next();
                    closed = true;
                    break;
                }
                if next.is_ascii_alphanumeric() || next == '_' || next == '(' || next == ')' {
                    var_name.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            if closed && !var_name.is_empty() {
                if let Ok(val) = std::env::var(&var_name) {
                    expanded.push_str(&val);
                } else {
                    expanded.push('%');
                    expanded.push_str(&var_name);
                    expanded.push('%');
                }
            } else {
                expanded.push('%');
                expanded.push_str(&var_name);
            }
        } else {
            expanded.push(c);
        }
    }
    normalize_lexical(&base.join(expanded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_name_is_a_single_local_component() {
        for invalid in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(!is_valid_entry_name(invalid));
        }
        assert!(is_valid_entry_name(".configuração"));
        assert_eq!(is_valid_entry_name("C:relative"), !cfg!(windows));
    }

    #[test]
    fn selection_matches_pairwise_comparison_and_preserves_ties() {
        let mut input: Vec<PathBuf> = [
            "proj/z/filho",
            "proj/á",
            "proj/b",
            "proj/z",
            "proj/./z/../b",
            "proj/zz",
            "proj/a",
            "proj/A",
            "proj/á/sub",
            "proj/a\u{301}",
            "proj/a\u{301}/arquivo",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            for b in [0xfe, 0xff] {
                let p = Path::new("proj").join(std::ffi::OsStr::from_bytes(&[b]));
                input.extend([p.join("filho"), p]);
            }
        }
        for _ in 0..input.len() {
            let mut sorted: Vec<_> = input.iter().map(|p| normalize_lexical(p)).collect();
            sorted.sort_by_key(|p| p.as_os_str().len());
            let mut expected: Vec<PathBuf> = Vec::new();
            for path in sorted {
                if !expected
                    .iter()
                    .any(|parent| is_same_or_child(&path, parent))
                {
                    expected.push(path);
                }
            }
            assert_eq!(normalize_roots(&input), expected);
            input.rotate_left(1);
        }
    }
}
