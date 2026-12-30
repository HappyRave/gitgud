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

/// Extensions that execute code or open shell handlers directly when handed to the OS.
const BLOCKED_OPEN_EXTS: &[&str] = &[
    "exe",
    "bat",
    "cmd",
    "com",
    "pif",
    "scr",
    "msi",
    "msp",
    "mst",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "lnk",
    "url",
    "reg",
    "msc",
    "cpl",
    "jar",
    "inf",
    "scf",
    "sh",
    "command",
    "app",
    "dmg",
    "pkg",
    "appimage",
    "desktop",
    "dll",
    "ocx",
    "py",
    "pyw",
    "pyz",
    "pyzw",
    "wsc",
    "sct",
    "chm",
    "xll",
    "gadget",
    "application",
    "appref-ms",
    "settingcontent-ms",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "diagcab",
];

/// Refuses `name`, a file's, when opening it in its default app would run it.
///
/// # Errors
/// [`Error::Refused`] for executable or script files.
pub fn ensure_opens_safely(name: &str) -> Result<(), Error> {
    let clean = name.trim_end_matches(['.', ' ']);
    let ext = clean.rsplit_once('.').map_or("", |(_, ext)| ext);
    if BLOCKED_OPEN_EXTS
        .iter()
        .any(|blocked| ext.eq_ignore_ascii_case(blocked))
    {
        return Err(Error::Refused(format!(
            "refusing to open executable or script file {name} in its default app"
        )));
    }
    Ok(())
}

/// Writes `bytes` as a read-only copy named after `path` (with `label` in the name, so
/// two versions can be open at once) and returns where.
///
/// # Errors
/// [`Error::Refused`] for executable or script files, [`Error::Read`] when the copy can't be written.
pub fn write_open_copy(path: &str, label: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
    let name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    ensure_opens_safely(name)?;
    let clean_name = name.trim_end_matches(['.', ' ']);
    let (stem, ext) = clean_name.rsplit_once('.').unwrap_or((clean_name, ""));
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path_hash = xxhash_rust::xxh64::xxh64(path.as_bytes(), 0) as u32;
    let dir = open_copies_dir().join(format!("{path_hash:08x}"));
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
    clear_readonly_recursive(dir);
    if let Err(e) = std::fs::remove_dir_all(dir) {
        eprintln!("gitgud: cannot delete {}: {e}", dir.display());
    }
}

fn clear_readonly_recursive(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                clear_readonly_recursive(&path);
            } else {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(&path, perms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn copies_are_read_only_rewritten_and_cleaned_up() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

    #[test]
    fn files_of_the_same_name_in_two_folders_are_open_side_by_side() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let [a, b] = ["Boats", "Cars"]
            .map(|dir| write_open_copy(&format!("{dir}/horn.wav"), "HEAD", dir.as_bytes()));
        assert_eq!(std::fs::read(a.unwrap()).unwrap(), b"Boats");
        assert_eq!(std::fs::read(b.unwrap()).unwrap(), b"Cars");
        clean_open_copies();
    }

    #[test]
    fn refuses_executable_and_script_extensions() {
        let _one = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for bad in [
            "run.exe",
            "SETUP.EXE",
            "fix.bat",
            "fix.bat.",
            "script.ps1",
            "launch.cmd",
            "evil.lnk",
            "macro.vbs",
            "drop.msi",
            "tool.sh",
            "build.py",
            "setup.msix",
            "open.appref-ms",
        ] {
            let err = write_open_copy(bad, "HEAD", b"payload").unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{bad}: {err:?}");
        }
        let ok = write_open_copy("Assets/scene.asset", "HEAD", b"%YAML 1.1").unwrap();
        assert!(ok.is_file());
        clean_open_copies();
    }
}
