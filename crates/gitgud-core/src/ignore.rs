use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::repo::{Error, Repo, read_err};

pub const GITIGNORE: &str = ".gitignore";

/// What "Ignore…" on an untracked file covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum IgnoreScope {
    File,
    Folder,
    Extension,
}

impl Repo {
    /// Adds the pattern for `path` at `scope` (and its `.meta`'s, when there is one) to the root
    /// `.gitignore`.
    ///
    /// # Errors
    /// [`Error::Refused`] when the file has no folder or extension to ignore, [`Error::Read`] when
    /// `.gitignore` can't be read or written.
    pub fn ignore(&self, path: &str, scope: IgnoreScope) -> Result<(), Error> {
        let has_meta = |p: &str| self.root().join(format!("{p}.meta")).exists();
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let mut lines = Vec::new();
        match scope {
            IgnoreScope::File => {
                lines.push(format!("/{}", escape(path)));
                if has_meta(path) {
                    lines.push(format!("/{}.meta", escape(path)));
                }
            }
            IgnoreScope::Folder => {
                if folder.is_empty() {
                    return Err(Error::Refused(format!("{path} isn't in a folder")));
                }
                lines.push(format!("/{}/", escape(folder)));
                if has_meta(folder) {
                    lines.push(format!("/{}.meta", escape(folder)));
                }
            }
            IgnoreScope::Extension => {
                let ext = name
                    .rsplit_once('.')
                    .map(|(_, ext)| ext)
                    .filter(|ext| !ext.is_empty())
                    .ok_or_else(|| Error::Refused(format!("{name} has no extension")))?;
                lines.push(format!("*.{}", escape(ext)));
                if has_meta(path) {
                    lines.push(format!("*.{}.meta", escape(ext)));
                }
            }
        }
        append_lines(&self.root().join(GITIGNORE), &lines)
    }
}

/// Adds the `lines` the file at `path` doesn't have yet at its end, in its own line ends. A missing
/// file is created.
pub(crate) fn append_lines(path: &Path, lines: &[String]) -> Result<(), Error> {
    let mut bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(read_err(e)),
    };
    let eol: &[u8] = if bytes.windows(2).any(|w| w == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let missing: Vec<&String> = lines
        .iter()
        .filter(|line| {
            !bytes
                .split(|b| *b == b'\n')
                .any(|had| had.strip_suffix(b"\r").unwrap_or(had) == line.as_bytes())
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        bytes.extend_from_slice(eol);
    }
    for line in missing {
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(eol);
    }
    fs::write(path, bytes).map_err(read_err)
}

/// `text` taken literally in a gitignore pattern.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '?' | '[') {
            out.push('\\');
        }
        out.push(c);
    }
    if out.ends_with(' ') {
        out.insert(out.len() - 1, '\\');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn untracked(repo: &TestRepo) -> Vec<String> {
        crate::repo::open(repo.path())
            .unwrap()
            .status()
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.path)
            .filter(|p| p != GITIGNORE)
            .collect()
    }

    fn ignore(repo: &TestRepo, path: &str, scope: IgnoreScope) -> Result<(), Error> {
        crate::repo::open(repo.path()).unwrap().ignore(path, scope)
    }

    fn gitignore(repo: &TestRepo) -> String {
        fs::read_to_string(repo.path().join(GITIGNORE)).unwrap()
    }

    #[test]
    fn ignores_one_file_and_its_meta_only() {
        let repo = TestRepo::init();
        repo.write("logs [1]/a.log", "x")
            .write("logs [1]/a.log.meta", "x")
            .write("logs 1/a.log", "x")
            .write("a.log", "x");
        ignore(&repo, "logs [1]/a.log", IgnoreScope::File).unwrap();
        assert_eq!(
            gitignore(&repo),
            "/logs \\[1]/a.log\n/logs \\[1]/a.log.meta\n"
        );
        assert_eq!(untracked(&repo), ["a.log", "logs 1/a.log"]);
    }

    #[test]
    fn ignores_a_folder_or_every_file_of_a_type() {
        let repo = TestRepo::init();
        repo.write("Assets/Recordings/a.mp4", "x")
            .write("Assets/Recordings.meta", "x")
            .write("b.mp4", "x")
            .write("c.txt", "x");
        ignore(&repo, "Assets/Recordings/a.mp4", IgnoreScope::Folder).unwrap();
        assert_eq!(untracked(&repo), ["b.mp4", "c.txt"]);
        ignore(&repo, "b.mp4", IgnoreScope::Extension).unwrap();
        assert_eq!(untracked(&repo), ["c.txt"]);
    }

    #[test]
    fn keeps_what_the_file_holds_and_its_line_ends() {
        let repo = TestRepo::init();
        fs::write(repo.path().join(GITIGNORE), b"# caf\xe9\r\n/a.txt").unwrap();
        repo.write("a.txt", "x").write("b.txt", "x");
        ignore(&repo, "a.txt", IgnoreScope::File).unwrap();
        ignore(&repo, "b.txt", IgnoreScope::File).unwrap();
        assert_eq!(
            fs::read(repo.path().join(GITIGNORE)).unwrap(),
            b"# caf\xe9\r\n/a.txt\r\n/b.txt\r\n"
        );
    }

    #[test]
    fn refuses_what_has_no_folder_or_extension() {
        let repo = TestRepo::init();
        repo.write("Makefile", "x");
        for scope in [IgnoreScope::Folder, IgnoreScope::Extension] {
            assert!(matches!(
                ignore(&repo, "Makefile", scope),
                Err(Error::Refused(_))
            ));
        }
        assert!(!repo.path().join(GITIGNORE).exists());
    }
}
