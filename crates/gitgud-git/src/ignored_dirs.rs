use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gix::bstr::BStr;

use crate::repo::{Error, read_err};

const MAX_KNOWN: usize = 4096;

/// Which folders git ignores, asked once per folder.
pub(crate) struct IgnoredDirs {
    repo: gix::Repository,
    known: HashMap<PathBuf, bool>,
    index: Option<gix::worktree::Index>,
}

impl IgnoredDirs {
    pub(crate) fn new(repo: gix::Repository) -> Self {
        Self {
            repo,
            known: HashMap::new(),
            index: None,
        }
    }

    /// After a `.gitignore` or the index changed.
    pub(crate) fn forget(&mut self) {
        self.known.clear();
        self.index = None;
    }

    /// Whether `rel` (from the root) is in or is an ignored folder with nothing git follows.
    pub(crate) fn covers(&mut self, rel: &Path) -> bool {
        let mut dirs: Vec<&Path> = rel
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        dirs.reverse();
        for dir in dirs {
            let ignored = match self.known.get(dir) {
                Some(&ignored) => ignored,
                None => {
                    if dir == rel && !self.is_dir(rel) {
                        return false;
                    }
                    // Unsure means not ignored: a refresh too many is harmless.
                    let ignored = self.ask(dir).unwrap_or(false);
                    if self.known.len() >= MAX_KNOWN {
                        self.known.clear();
                    }
                    self.known.insert(dir.to_owned(), ignored);
                    ignored
                }
            };
            if ignored {
                return true;
            }
        }
        false
    }

    fn is_dir(&self, rel: &Path) -> bool {
        self.repo.workdir().is_some_and(|w| w.join(rel).is_dir())
    }

    fn ask(&mut self, dir: &Path) -> Result<bool, Error> {
        // The rules are read from disk: an empty index spares a walk over every entry.
        let none = gix::index::State::new(self.repo.object_hash());
        let excluded = self
            .repo
            .excludes(&none, None, Default::default())
            .map_err(read_err)?
            .at_path(dir, Some(gix::index::entry::Mode::DIR))
            .map_err(read_err)?
            .is_excluded();
        if !excluded {
            return Ok(false);
        }
        let dir = gix::path::into_bstr(dir).map_err(read_err)?;
        let mut prefix = gix::path::to_unix_separators_on_windows(dir).into_owned();
        prefix.push(b'/');
        if self.index.is_none() {
            self.index = Some(self.repo.index_or_empty().map_err(read_err)?);
        }
        let index = self.index.as_ref().expect("just loaded");
        Ok(index.prefixed_entries(BStr::new(&prefix)).is_none())
    }
}
