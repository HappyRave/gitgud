use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::{REFRESH_THREADS, ScanGroup, ScanResult, ScannedRepo, display_path, repo_display_name};
use crate::paths::path_key;
use crate::repo::Error;
use crate::sync::lock;

const MAX_SCAN_DIRS: usize = 50_000;

struct ActiveGuard<'a> {
    q: &'a Mutex<(Vec<(PathBuf, usize)>, usize)>,
    cv: &'a std::sync::Condvar,
}

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        let mut q = lock(self.q);
        q.1 = q.1.saturating_sub(1);
        if q.0.is_empty() && q.1 == 0 {
            self.cv.notify_all();
        }
    }
}

/// Scans `root` up to `max_depth` directories deep for git repositories, grouping by parent
/// folder and suggesting nested folder names from the disk layout.
///
/// # Errors
/// [`Error::Refused`] if `root` doesn't exist or isn't a directory.
pub fn scan_folder(
    root: &Path,
    existing_paths: &[String],
    max_depth: usize,
) -> Result<ScanResult, Error> {
    if !root.is_dir() {
        return Err(Error::Refused(format!(
            "{} is not an existing folder",
            root.display()
        )));
    }
    let started = Instant::now();
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let root_display = display_path(&canon_root);
    let existing: HashSet<String> = existing_paths.iter().map(|p| path_key(p)).collect();

    let found_repos: Mutex<Vec<(String, ScannedRepo)>> = Mutex::new(Vec::new());
    let queue_state = (
        Mutex::new((vec![(canon_root.clone(), 0usize)], 0usize)),
        std::sync::Condvar::new(),
    );
    let visited_dirs = AtomicUsize::new(0);

    std::thread::scope(|s| {
        for _ in 0..REFRESH_THREADS {
            let existing = &existing;
            let found_repos = &found_repos;
            let root_display = &root_display;
            let (q_lock, cv) = &queue_state;
            let visited_dirs = &visited_dirs;
            s.spawn(move || {
                loop {
                    let (dir, depth) = {
                        let mut q = lock(q_lock);
                        loop {
                            if let Some(item) = q.0.pop() {
                                q.1 += 1;
                                break item;
                            }
                            if q.1 == 0 {
                                return;
                            }
                            q = cv
                                .wait(q)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                    };
                    let _active = ActiveGuard { q: q_lock, cv };

                    if dir.join(".git").exists() {
                        let repo_path = display_path(&dir);
                        let already = existing.contains(&path_key(&repo_path));
                        let name = repo_display_name(&repo_path);
                        let parent = dir
                            .parent()
                            .map_or_else(|| root_display.clone(), display_path);
                        lock(found_repos).push((
                            parent,
                            ScannedRepo {
                                name,
                                path: repo_path,
                                already_in_library: already,
                            },
                        ));
                    } else if depth < max_depth
                        && visited_dirs.fetch_add(1, Ordering::Relaxed) < MAX_SCAN_DIRS
                        && let Ok(entries) = std::fs::read_dir(&dir)
                    {
                        let mut children = Vec::new();
                        for entry in entries.flatten() {
                            let Ok(ft) = entry.file_type() else {
                                continue;
                            };
                            if !ft.is_dir() || ft.is_symlink() {
                                continue;
                            }
                            let name = entry.file_name();
                            if should_skip_scan_dir(&name.to_string_lossy()) {
                                continue;
                            }
                            children.push((entry.path(), depth + 1));
                        }
                        if !children.is_empty() {
                            let mut q = lock(q_lock);
                            q.0.extend(children);
                            cv.notify_all();
                        }
                    }
                }
            });
        }
    });

    let mut by_dir: BTreeMap<String, Vec<ScannedRepo>> = BTreeMap::new();
    for (parent, repo) in found_repos.into_inner().unwrap_or_default() {
        by_dir.entry(parent).or_default().push(repo);
    }

    let mut total_found = 0usize;
    let mut groups: Vec<ScanGroup> = by_dir
        .into_iter()
        .map(|(dir, mut repos)| {
            repos.sort_by_key(|a| a.name.to_lowercase());
            total_found += repos.len();
            let suggested = suggest_folder_name(Path::new(&root_display), Path::new(&dir));
            ScanGroup {
                dir,
                suggested_folder: suggested,
                repos,
            }
        })
        .collect();
    groups.sort_by_key(|a| a.dir.to_lowercase());

    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(ScanResult {
        root: root_display,
        total_found,
        elapsed_ms,
        groups,
        gone: Vec::new(),
    })
}

fn should_skip_scan_dir(name: &str) -> bool {
    const SKIP: &[&str] = &[
        ".git",
        "node_modules",
        "target",
        "Library",
        "Temp",
        "obj",
        "bin",
        ".vs",
        ".venv",
        "$RECYCLE.BIN",
        "System Volume Information",
        "AppData",
        "Builds",
        "Windows",
        "Program Files",
        "Program Files (x86)",
        "ProgramData",
    ];
    name.starts_with('.')
        || SKIP.iter().any(|s| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(s)
            } else {
                name == *s
            }
        })
}

fn suggest_folder_name(root: &Path, group_dir: &Path) -> String {
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    let Ok(rel) = group_dir.strip_prefix(root) else {
        return repo_display_name(&display_path(group_dir));
    };
    let mut parts: Vec<String> = Vec::new();
    if let Some(rn) = root_name {
        parts.push(rn);
    }
    for comp in rel.components() {
        if let std::path::Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().into_owned());
        }
    }
    if parts.is_empty() {
        "Repositories".to_owned()
    } else {
        parts.join(" / ")
    }
}

/// The deepest folder containing the parent folder of every path in `repos`.
pub(super) fn common_parent<'a>(repos: impl Iterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut common: Option<Vec<std::path::Component<'a>>> = None;
    for repo in repos {
        let parts: Vec<_> = repo.parent()?.components().collect();
        common = Some(match common {
            None => parts,
            Some(prev) => prev
                .into_iter()
                .zip(parts)
                .take_while(|(a, b)| {
                    path_key(&a.as_os_str().to_string_lossy())
                        == path_key(&b.as_os_str().to_string_lossy())
                })
                .map(|(a, _)| a)
                .collect(),
        });
    }
    let common = common?;
    // Sharing only a drive (or `/`) means the repositories have nothing in common to rescan.
    if !common
        .iter()
        .any(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(common.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_thread_that_panics_does_not_leave_the_others_waiting() {
        let (q, cv) = (Mutex::new((Vec::new(), 1)), std::sync::Condvar::new());
        std::thread::scope(|s| {
            let scanning = s.spawn(|| {
                let _active = ActiveGuard { q: &q, cv: &cv };
                panic!("on purpose");
            });
            assert!(scanning.join().is_err());
        });
        assert_eq!(lock(&q).1, 0);
    }
}
