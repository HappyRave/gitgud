use std::path::{Path, PathBuf};
use std::time::Duration;

use gitgud_git::repo::{Error, read_err};

fn all_copies_dir() -> PathBuf {
    std::env::temp_dir().join("gitgud-open")
}

/// Where "Open in default app" copies are written for this run of gitgud.
fn open_copies_dir() -> PathBuf {
    all_copies_dir().join(std::process::id().to_string())
}

/// Writes `bytes` as a read-only copy named after `path` (with `label` in the name, so
/// two versions can be open at once) and returns where.
///
/// # Errors
/// [`Error::Read`] when the copy can't be written.
pub fn write_open_copy(path: &str, label: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
    let name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = open_copies_dir();
    std::fs::create_dir_all(&dir).map_err(read_err)?;
    let file = dir.join(if ext.is_empty() {
        format!("{stem} ({safe})")
    } else {
        format!("{stem} ({safe}).{ext}")
    });
    // An earlier copy (the same version opened again) is read-only.
    match std::fs::metadata(&file) {
        Ok(old) => {
            let mut perms = old.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(&file, perms).map_err(read_err)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(read_err(e)),
    }
    std::fs::write(&file, bytes).map_err(read_err)?;
    let mut perms = std::fs::metadata(&file).map_err(read_err)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&file, perms).map_err(read_err)?;
    Ok(file)
}

/// Deletes this run's copies (when gitgud closes).
pub fn clean_open_copies() {
    remove_copies(&open_copies_dir());
}

/// Deletes copies left by runs that didn't close cleanly: folders untouched for a day,
/// so another gitgud still running keeps its own.
pub fn clean_stale_open_copies() {
    let Ok(entries) = std::fs::read_dir(all_copies_dir()) else {
        return;
    };
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old {
            remove_copies(&entry.path());
        }
    }
}

fn remove_copies(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    for f in files.flatten() {
        if let Ok(meta) = f.metadata() {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(f.path(), perms);
        }
    }
    if let Err(e) = std::fs::remove_dir_all(dir) {
        eprintln!("gitgud: cannot delete {}: {e}", dir.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_read_only_rewritten_and_cleaned_up() {
        let copy = write_open_copy("Assets/Audio/horn.wav", "HEAD 1a2b", b"RIFF-one").unwrap();
        assert!(copy.ends_with("horn (HEAD-1a2b).wav"));
        assert_eq!(std::fs::read(&copy).unwrap(), b"RIFF-one");
        assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
        let again = write_open_copy("Assets/Audio/horn.wav", "HEAD 1a2b", b"RIFF-new").unwrap();
        assert_eq!(again, copy, "opened again: the read-only copy is rewritten");
        assert_eq!(std::fs::read(&copy).unwrap(), b"RIFF-new");
        clean_open_copies();
        assert!(!copy.exists());
    }
}
