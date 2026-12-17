//! The repositories already on this PC, offered while the Library is empty.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::library::{DEFAULT_SCAN_DEPTH, display_path, scan_folder};
use crate::paths::path_key;

/// Folders people keep repositories in, under their home or their Documents. `GitHub` is where
/// GitHub Desktop clones to, `source/repos` where Visual Studio does.
const USUAL: &[&str] = &[
    "Projects",
    "repos",
    "source/repos",
    "dev",
    "code",
    "git",
    "src",
    "GitHub",
    "workspace",
];

/// The user's own folders on this PC.
#[derive(Debug, Clone)]
pub struct UserFolders {
    pub home: PathBuf,
    pub documents: Option<PathBuf>,
    /// `%LOCALAPPDATA%`, where Sourcetree keeps its list.
    pub local_data: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundRepo {
    pub name: String,
    pub path: String,
    /// The path as people read it: from their home folder when it's inside.
    pub shown: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundRepos {
    /// Where the repositories came from: folders, and "Sourcetree".
    pub places: Vec<String>,
    /// By name.
    pub repos: Vec<FoundRepo>,
}

/// Looks for repositories in the usual folders and in Sourcetree's list.
#[must_use]
pub fn find_repos(user: &UserFolders) -> FoundRepos {
    let mut found = FoundRepos::default();
    let mut seen = HashSet::new();
    let mut take = |path: &Path, found: &mut FoundRepos| {
        let path = display_path(path);
        if seen.insert(path_key(&path)) {
            found.repos.push(FoundRepo {
                name: path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned(),
                shown: shown(&path, &user.home),
                path,
            });
        }
    };

    for base in std::iter::once(&user.home).chain(&user.documents) {
        for folder in USUAL.iter().map(|name| base.join(name)) {
            let Ok(scan) = scan_folder(&folder, &[], DEFAULT_SCAN_DEPTH) else {
                continue;
            };
            let before = found.repos.len();
            for repo in scan.groups.iter().flat_map(|g| &g.repos) {
                take(Path::new(&repo.path), &mut found);
            }
            if found.repos.len() > before {
                found.places.push(shown(&scan.root, &user.home));
            }
        }
    }

    let listed: Vec<PathBuf> = user
        .local_data
        .iter()
        .flat_map(|local| sourcetree_bookmarks(local))
        .filter(|path| path.join(".git").exists())
        .collect();
    for path in &listed {
        take(path, &mut found);
    }
    if !listed.is_empty() {
        found.places.push("Sourcetree".to_owned());
    }
    found.repos.sort_by_key(|r| r.name.to_lowercase());
    found
}

fn shown(path: &str, home: &Path) -> String {
    Path::new(path)
        .strip_prefix(display_path(home))
        .map_or_else(|_| path.to_owned(), |p| p.to_string_lossy().into_owned())
}

/// The paths in Sourcetree's `bookmarks.xml`; none when it isn't installed.
fn sourcetree_bookmarks(local_data: &Path) -> Vec<PathBuf> {
    let file = local_data.join("Atlassian/SourceTree/bookmarks.xml");
    let Ok(xml) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    xml.split("<Path>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</Path>"))
        .map(|(path, _)| PathBuf::from(unescape(path.trim())))
        .filter(|path| path.is_absolute())
        .collect()
}

fn unescape(xml: &str) -> String {
    xml.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(at: &Path) {
        std::fs::create_dir_all(at.join(".git")).unwrap();
    }

    #[test]
    fn finds_repos_in_the_usual_folders_and_sourcetrees_list_once_each() {
        let home = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let home_dir = home.path();
        let documents = home_dir.join("Documents");
        let local = home_dir.join("AppData/Local");
        repo(&home_dir.join("source/repos/tool"));
        repo(&documents.join("Projects/games/boat"));
        repo(&documents.join("Letters/not-looked-at"));
        repo(&elsewhere.path().join("R&D"));
        let listed = [
            documents.join("Projects/games/boat"),
            elsewhere.path().join("R&amp;D"),
            elsewhere.path().join("gone"),
        ]
        .map(|p| format!("<TreeViewNode><Path>{}</Path></TreeViewNode>", p.display()));
        std::fs::create_dir_all(local.join("Atlassian/SourceTree")).unwrap();
        std::fs::write(
            local.join("Atlassian/SourceTree/bookmarks.xml"),
            format!("<A><Path />{}<Path></Path></A>", listed.concat()),
        )
        .unwrap();

        let found = find_repos(&UserFolders {
            home: home_dir.to_path_buf(),
            documents: Some(documents),
            local_data: Some(local),
        });

        let slash = |s: &str| s.replace('\\', "/");
        let names: Vec<&str> = found.repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["boat", "R&D", "tool"]);
        assert_eq!(
            slash(&found.repos[0].shown),
            "Documents/Projects/games/boat"
        );
        assert_eq!(found.repos[1].shown, found.repos[1].path, "outside home");
        assert!(Path::new(&found.repos[2].path).is_absolute());
        let places: Vec<String> = found.places.iter().map(|p| slash(p)).collect();
        assert_eq!(places, ["source/repos", "Documents/Projects", "Sourcetree"]);
    }

    #[test]
    fn finds_nothing_on_an_empty_pc() {
        let home = tempfile::tempdir().unwrap();
        let found = find_repos(&UserFolders {
            home: home.path().to_path_buf(),
            documents: None,
            local_data: Some(home.path().join("nowhere")),
        });
        assert_eq!(found, FoundRepos::default());
    }

    #[test]
    #[ignore = "reads this PC"]
    fn finds_my_repos_here() {
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let started = std::time::Instant::now();
        let found = find_repos(&UserFolders {
            documents: Some(home.join("Documents")),
            local_data: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            home,
        });
        println!(
            "{} repos in {:?} from {:?}",
            found.repos.len(),
            started.elapsed(),
            found.places
        );
    }
}
