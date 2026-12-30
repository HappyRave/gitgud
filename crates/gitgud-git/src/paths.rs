use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use crate::repo::Error;

/// Lowercased file extension without the leading dot.
#[must_use]
pub fn extension_lower(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Comparison key of a path as text: `/` between parts, case-folded on Windows.
#[must_use]
pub fn path_key(path: &str) -> String {
    let s = path.trim().replace('\\', "/");
    let stripped = s.strip_prefix("//?/").unwrap_or(&s);
    let trimmed = stripped.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_owned()
    }
}

/// `path` without the `\\?\` prefix Windows gives resolved paths, which many programs refuse.
#[must_use]
pub fn plain_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(share) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
    }
}

/// Comparison key of a folder on disk, links and short names resolved; one that's gone is
/// taken as written.
pub fn folder_key(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    PathBuf::from(path_key(&resolved.to_string_lossy()))
}

/// Whether `name` opens the `.git` folder: on Windows `.git.`, `.git ` and the short name
/// `GIT~1` do too.
pub(crate) fn is_git_dir(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    if cfg!(windows) {
        let trimmed = name.trim_end_matches(['.', ' ']);
        trimmed.eq_ignore_ascii_case(".git") || trimmed.to_ascii_uppercase().starts_with("GIT~")
    } else {
        name == ".git"
    }
}

/// Whether `path` is written as git writes a file's path: `/` between parts, no `.`, `..`,
/// drive or root.
pub fn is_repo_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', '\0'])
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// `root` joined with repo-relative `path`, refused when it would leave `root`, through a
/// link too.
///
/// # Errors
/// [`Error::Refused`] for an absolute path or one climbing out with `..`.
pub fn inside(root: &Path, path: Option<&str>) -> Result<PathBuf, Error> {
    let Some(path) = path.filter(|p| !p.is_empty()) else {
        return Ok(root.to_path_buf());
    };
    let joined = join_below(root, path)?;
    if leads_outside(root, &joined)? {
        return Err(Error::Refused(format!(
            "{path} isn't inside the repository"
        )));
    }
    Ok(joined)
}

/// The work-tree file `path` names, refused in `.git` or outside `root`. The file itself may
/// be a link leading out: git tracks the link, not what it points to.
///
/// # Errors
/// [`Error::Refused`], or [`Error::Read`] when a folder on the way can't be resolved.
pub fn work_tree_path(root: &Path, path: &str) -> Result<PathBuf, Error> {
    if path.is_empty() || path.contains('\0') {
        return Err(Error::Refused("path cannot be empty".into()));
    }
    let joined = join_below(root, path)?;
    if Path::new(path).iter().any(is_git_dir) {
        return Err(Error::Refused(format!("{path} isn't inside the work tree")));
    }
    if leads_outside(root, joined.parent().unwrap_or(root))? {
        return Err(Error::Refused(format!(
            "{path} resolves outside the repository"
        )));
    }
    Ok(joined)
}

fn join_below(root: &Path, path: &str) -> Result<PathBuf, Error> {
    let rel = Path::new(path);
    if rel
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(Error::Refused(format!(
            "{path} isn't inside the repository"
        )));
    }
    Ok(root.join(rel))
}

/// Whether the nearest existing entry at or above `path` is, links resolved, outside `root`.
/// Handles dangling symlinks by resolving `read_link` targets lexically against their parent.
fn leads_outside(root: &Path, path: &Path) -> Result<bool, Error> {
    let Ok(root) = std::fs::canonicalize(root) else {
        return Ok(false);
    };
    let root_key = path_key(&plain_path(&root));
    let root_prefix = format!("{root_key}/");
    let inside_root = |p: &Path| {
        let key = path_key(&plain_path(p));
        key == root_key || key.starts_with(&root_prefix)
    };
    for ancestor in path.ancestors() {
        let Ok(meta) = std::fs::symlink_metadata(ancestor) else {
            continue;
        };
        if let Ok(resolved) = std::fs::canonicalize(ancestor) {
            return Ok(!inside_root(&resolved));
        }
        if meta.file_type().is_symlink() {
            let mut cur = ancestor.to_path_buf();
            for _ in 0..16 {
                let Ok(target) = std::fs::read_link(&cur) else {
                    break;
                };
                let joined = if target.is_absolute() {
                    target
                } else {
                    cur.parent().unwrap_or(Path::new(".")).join(target)
                };
                let norm = normalize_lexical(&joined);
                if let Ok(resolved) = std::fs::canonicalize(&norm) {
                    return Ok(!inside_root(&resolved));
                }
                if std::fs::symlink_metadata(&norm).is_ok_and(|m| m.file_type().is_symlink()) {
                    cur = norm;
                    continue;
                }
                return Ok(!inside_root(&norm));
            }
            return Ok(true);
        }
        return Ok(!inside_root(ancestor));
    }
    Ok(false)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            _ => out.push(comp),
        }
    }
    out
}

/// The bytes of the file at `path`, `None` when there is none.
///
/// # Errors
/// [`Error::Read`] naming `path` when it is there but can't be read.
pub fn read_present(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unreadable(path, &e)),
    }
}

/// `err`, met while reading `path`, as an [`Error::Read`] that names it with `/`.
#[must_use]
pub fn unreadable(path: &Path, err: &std::io::Error) -> Error {
    let path = path.to_string_lossy().replace('\\', "/");
    Error::Read(format!("can't read {path}: {err}"))
}

pub(crate) fn symlink_git_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        target.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        target.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

pub(crate) fn remove_worktree_path(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        #[cfg(windows)]
        Err(_) if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) => {
            match std::fs::remove_dir(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        }
        other => other,
    }
}

/// Git's C-style quoting for paths with characters a patch header can't hold raw.
pub(crate) fn quote(path: &str) -> String {
    if !path
        .chars()
        .any(|c| matches!(c, '"' | '\\' | '\t' | '\n' | '\r') || c.is_control())
    {
        return path.to_owned();
    }
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            c if c.is_control() => {
                for &b in c.encode_utf8(&mut [0; 4]).as_bytes() {
                    out.push_str(&format!("\\{b:03o}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_slashes_prefixes_and_windows_case() {
        let a = path_key(r"\\?\C:\Work\École\");
        let b = path_key("c:/work/école");
        assert_eq!(a == b, cfg!(windows));
    }

    #[test]
    fn plain_paths_lose_the_long_path_prefix() {
        let plain = |p: &str| plain_path(Path::new(p));
        assert_eq!(plain(r"\\?\C:\Work\a"), r"C:\Work\a");
        assert_eq!(plain(r"\\?\UNC\nas\art\a"), r"\\nas\art\a");
        assert_eq!(plain("/work/a"), "/work/a");
    }

    #[cfg(windows)]
    #[test]
    fn keys_match_the_ui_copy() {
        let cases: Vec<(String, String)> =
            serde_json::from_str(include_str!("../../../src/lib/library/pathKey.cases.json"))
                .unwrap();
        for (path, key) in cases {
            assert_eq!(path_key(&path), key, "{path}");
        }
    }

    #[test]
    fn a_folder_has_one_key_however_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Sub");
        std::fs::create_dir(&sub).unwrap();
        assert_eq!(folder_key(&sub), folder_key(&sub.join("../Sub")));
        assert_ne!(folder_key(&sub), folder_key(dir.path()));
        if cfg!(windows) {
            assert_eq!(folder_key(&sub), folder_key(&dir.path().join("SUB")));
        }
    }

    #[test]
    fn repo_paths_are_the_ones_git_writes() {
        for good in ["a.txt", "Assets/My Scene.unity", ".git/config", "a..b/c"] {
            assert!(is_repo_path(good), "{good}");
        }
        for bad in ["", "/a", "../a", "a/../b", "./a", r"a\b", "a\0b"] {
            assert!(!is_repo_path(bad), "{bad:?}");
        }
        assert_eq!(is_repo_path("C:/a"), !cfg!(windows));
    }

    #[test]
    fn paths_stay_inside_the_repository() {
        let root = Path::new("C:/work/repo");
        assert_eq!(inside(root, None).unwrap(), root);
        assert_eq!(inside(root, Some("a/b.cs")).unwrap(), root.join("a/b.cs"));
        for bad in ["../x", "a/../../x", "C:/Windows", "/etc"] {
            assert!(
                matches!(inside(root, Some(bad)), Err(Error::Refused(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn nothing_in_git_or_outside_is_a_work_tree_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for good in ["a.txt", "./a.txt", "gone/deep/a.txt", "x.git/a"] {
            assert!(work_tree_path(root, good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "../a",
            "a/../../b",
            "/a",
            ".git/config",
            "sub/.git/HEAD",
        ] {
            assert!(
                matches!(work_tree_path(root, bad), Err(Error::Refused(_))),
                "{bad:?}"
            );
        }
        if cfg!(windows) {
            for bad in [
                ".GIT/config",
                ".git./config",
                ".git /config",
                "GIT~1/config",
            ] {
                assert!(work_tree_path(root, bad).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn quote_escapes_control_characters() {
        assert_eq!(quote("plain/path.txt"), "plain/path.txt");
        assert_eq!(quote("a\r\n\t\"\\b"), "\"a\\r\\n\\t\\\"\\\\b\"");
        assert_eq!(quote("x\x01y"), "\"x\\001y\"");
    }

    #[test]
    fn dangling_symlink_outside_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let missing_outside = dir.path().join("missing-outside.txt");
        let link = root.join("dangling");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&missing_outside, &link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&missing_outside, &link);
        if made.is_ok() {
            assert!(matches!(
                inside(&root, Some("dangling")),
                Err(Error::Refused(_))
            ));
        }
    }
}
