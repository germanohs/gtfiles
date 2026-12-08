use crate::platform::paths::name_key;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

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

pub fn fallback_root() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from("C:\\")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/")
    }
}

/// Returns true if `path` represents a filesystem root (`/` on Unix, `C:\` or `\\srv\share` on Windows).
pub fn is_filesystem_root(path: &Path) -> bool {
    let norm = normalize_lexical(path);
    if norm == Path::new("/") {
        return true;
    }
    is_root_components(&norm)
}

pub fn normalize_lexical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| fallback_root())
            .join(path)
    };
    let mut out = PathBuf::new();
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
    let p = normalize_lexical(path);
    let par = normalize_lexical(parent);
    #[cfg(windows)]
    {
        let ps = p.to_string_lossy().to_ascii_lowercase();
        let pars = par.to_string_lossy().to_ascii_lowercase();
        if ps == pars {
            return true;
        }
        let pars_sep = if pars.ends_with('\\') || pars.ends_with('/') {
            pars
        } else {
            format!("{pars}\\")
        };
        ps.starts_with(&pars_sep)
    }
    #[cfg(not(windows))]
    {
        p == par || p.starts_with(&par)
    }
}

pub fn normalize_roots(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut unique: Vec<PathBuf> = paths
        .iter()
        .map(|p| normalize_lexical(p))
        .filter(|p| seen.insert(p.clone()))
        .collect();
    unique.sort_by_key(|p| p.as_os_str().len());
    let mut result: Vec<PathBuf> = Vec::with_capacity(unique.len());
    for p in unique {
        if !result.iter().any(|other| is_same_or_child(&p, other)) {
            result.push(p);
        }
    }
    result
}

/// Um nome livre para `path`: que não existe no disco nem em `reserved`, a lista de nomes já
/// tomados pela operação (guardados na forma de `name_key`). O nome devolvido entra na lista.
pub fn unique_path(path: &Path, is_directory: bool, reserved: &mut HashSet<PathBuf>) -> PathBuf {
    let fallback = fallback_root();
    let parent = path.parent().unwrap_or(fallback.as_path());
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

    let mut candidate = path.to_path_buf();
    let mut index = 2u32;
    while fs::symlink_metadata(&candidate).is_ok() || !reserved.insert(name_key(&candidate)) {
        candidate = parent.join(format!("{stem} ({index}){ext}"));
        index += 1;
    }
    candidate
}

/// Checks if a paste/drop into `target` would collide with any existing item (including symlinks).
pub fn detect_paste_conflicts(paths: &[PathBuf], target: &Path) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut conflicts = Vec::new();
    for p in paths {
        let full = normalize_lexical(p);
        if let Some(name) = full.file_name() {
            let name_str = name.to_string_lossy().into_owned();
            if !name_str.is_empty()
                && fs::symlink_metadata(target.join(name)).is_ok()
                && seen.insert(name_str.clone())
            {
                conflicts.push(name_str);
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
    let s = path.to_string_lossy();
    let normalized = if cfg!(windows) {
        let slashed = s.replace('\\', "/");
        if slashed.starts_with('/') {
            slashed
        } else {
            format!("/{slashed}")
        }
    } else {
        s.into_owned()
    };
    let encoded = utf8_percent_encode(&normalized, URI_ENCODE_SET);
    format!("file://{encoded}")
}

/// Parses `text/uri-list` or `x-special/gnome-copied-files` payload into local `PathBuf`s.
pub fn parse_uri_list(raw: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed == "copy"
            || trimmed == "cut"
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file://") {
            let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
            if let Ok(decoded) = percent_decode_str(path_part).decode_utf8()
                && !decoded.is_empty()
            {
                let candidate = if cfg!(windows) {
                    let s = decoded.as_ref();
                    // Strip leading slash in `file:///C:/...`
                    let stripped = if s.len() >= 3
                        && s.as_bytes()[0] == b'/'
                        && s.as_bytes()[1].is_ascii_alphabetic()
                        && s.as_bytes()[2] == b':'
                    {
                        &s[1..]
                    } else {
                        s
                    };
                    stripped.replace('/', "\\")
                } else {
                    decoded.into_owned()
                };
                paths.push(PathBuf::from(candidate));
            }
        }
    }
    paths
}

/// Expands `~`, `$VAR` (Unix), and `%VAR%` (Windows) environment variables in an address bar path.
pub fn expand_user_path_with_home(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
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
    normalize_lexical(Path::new(&expanded))
}

pub fn unescape_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
