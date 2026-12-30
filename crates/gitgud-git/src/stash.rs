use std::collections::{HashMap, HashSet};
use std::fs;

use gix::ObjectId;
use serde::Serialize;

use crate::cli::{GitCli, command_error, failure_message};
use crate::diff::{
    CommitDetail, FileDiff, Person, blob_at, commit_tree, file_diff_in_repo, find_commit,
    first_parent_tree, tree_files,
};
use crate::repo::{EntryKind, Error, Repo, Scratch, read_err};

/// One entry from `refs/stash` (`stash@{index}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StashEntry {
    pub index: usize,
    pub id: String,
    pub short_id: String,
    pub message: String,
    pub branch: String,
    pub time: i64,
    pub parent_id: String,
    /// The branch "Stash and switch" was switching to when it made this stash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_for: Option<String>,
}

fn message_flag(message: Option<&str>) -> Option<String> {
    message
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| format!("--message={m}"))
}

impl Repo {
    /// Stashes in stack order (`stash@{0}` first), each "Stash and switch" one with the
    /// branch it switched to. Zero git processes.
    ///
    /// # Errors
    /// [`Error::Read`] when `refs/stash`, its reflog or gitgud's record can't be read.
    pub fn stashes(&self) -> Result<Vec<StashEntry>, Error> {
        let mut entries = self.stash_entries()?;
        if !entries.is_empty() {
            let left = self.left_stashes().load::<HashMap<String, String>>()?;
            for e in &mut entries {
                e.left_for = left.as_ref().and_then(|l| l.get(&e.id)).cloned();
            }
        }
        Ok(entries)
    }

    /// Records that the newest stash was made by "Stash and switch" on the way to `to`,
    /// forgetting stashes gone since.
    ///
    /// # Errors
    /// The stash or gitgud's record can't be read or written.
    pub fn note_left_stash(&self, to: &str) -> Result<(), Error> {
        let record = self.left_stashes();
        let entries = self.stash_entries()?;
        let Some(newest) = entries.first() else {
            return Err(Error::Read("no stash was made".into()));
        };
        let mut left = record
            .load::<HashMap<String, String>>()?
            .unwrap_or_default();
        left.retain(|id, _| entries.iter().any(|e| &e.id == id));
        left.insert(newest.id.clone(), to.to_owned());
        record.save(&left)
    }

    fn left_stashes(&self) -> crate::state_file::StateFile {
        crate::state_file::StateFile::new(self, "left-stashes.json")
    }

    fn stash_entries(&self) -> Result<Vec<StashEntry>, Error> {
        let repo = self.gix();
        let Some(mut stash_ref) = repo.try_find_reference("refs/stash").map_err(read_err)? else {
            return Ok(Vec::new());
        };
        let reftable = repo.common_dir().join("reftable").is_dir();
        let log_path = repo.common_dir().join("logs/refs/stash");
        let log = if reftable {
            None
        } else {
            match fs::read(&log_path) {
                Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(read_err(e)),
            }
        };

        let mut entries = Vec::new();
        if let Some(text) = log {
            for (index, line) in text
                .lines()
                .rev()
                .filter(|l| !l.trim().is_empty())
                .enumerate()
            {
                if let Some(entry) = parse_reflog_line(&repo, index, line)? {
                    entries.push(entry);
                }
            }
            return Ok(entries);
        }

        let git = GitCli::new(&crate::git::locate_cached().map_err(read_err)?);
        let out = git.run(
            self.root(),
            &["stash", "list", "--format=%H%x1f%P%x1f%ct%x1f%gs"],
            None,
        )?;
        for (index, line) in out.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let cols: Vec<&str> = line.split('\x1f').collect();
            if cols.len() < 4 {
                continue;
            }
            let Ok(oid) = ObjectId::from_hex(cols[0].as_bytes()) else {
                continue;
            };
            let parent_id = cols[1].split_whitespace().next().unwrap_or("").to_owned();
            let time = cols[2].trim().parse::<i64>().unwrap_or(0);
            let (branch, message) = split_stash_message(cols[3]);
            entries.push(StashEntry {
                index,
                id: oid.to_string(),
                short_id: oid.to_hex_with_len(7).to_string(),
                message,
                branch,
                time,
                parent_id,
                left_for: None,
            });
        }
        if !entries.is_empty() {
            return Ok(entries);
        }

        // `refs/stash` without a reflog: only its tip is left.
        let tip = stash_ref.peel_to_id().map_err(read_err)?.detach();
        let commit = repo.find_commit(tip).map_err(read_err)?;
        let parent_id = commit
            .parent_ids()
            .next()
            .map(|p| p.to_string())
            .unwrap_or_default();
        let raw_msg = commit.message().map_err(read_err)?.summary().to_string();
        let time = commit
            .author()
            .map_err(read_err)?
            .time()
            .map_err(read_err)?
            .seconds;
        let (branch, message) = split_stash_message(&raw_msg);
        Ok(vec![StashEntry {
            index: 0,
            id: tip.to_string(),
            short_id: tip.to_hex_with_len(7).to_string(),
            message,
            branch,
            time,
            parent_id,
            left_for: None,
        }])
    }

    /// The commit holding a stash's `-u` untracked files, when it has one.
    ///
    /// # Errors
    /// [`Error::Read`] when `id` isn't a commit.
    pub fn stash_untracked_parent(&self, id: &str) -> Result<Option<String>, Error> {
        let repo = self.gix();
        let commit = find_commit(&repo, id)?;
        Ok(commit.parent_ids().nth(2).map(|p| p.to_string()))
    }

    /// Where the stash commit `id` is in the list now.
    ///
    /// # Errors
    /// [`Error::Refused`] when it's gone; [`Error::Read`] otherwise.
    pub fn stash_index(&self, id: &str) -> Result<usize, Error> {
        self.stash_entries()?
            .into_iter()
            .find(|e| e.id == id)
            .map(|e| e.index)
            .ok_or_else(|| Error::Refused("that stash isn't in the list any more".into()))
    }

    fn stash_entry(&self, index: usize) -> Result<StashEntry, Error> {
        self.stashes()?
            .into_iter()
            .find(|e| e.index == index)
            .ok_or_else(|| Error::Refused(format!("stash@{{{index}}} does not exist")))
    }

    /// Files and metadata of `stash@{index}`, including `-u` untracked files.
    ///
    /// # Errors
    /// [`Error::Refused`] when `index` doesn't exist; [`Error::Read`] otherwise.
    pub fn stash_detail(&self, index: usize) -> Result<CommitDetail, Error> {
        let entry = self.stash_entry(index)?;
        let repo = self.gix();
        let commit = find_commit(&repo, &entry.id)?;
        let author = commit.author().map_err(read_err)?;
        let committer = commit.committer().map_err(read_err)?;
        let parents: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();

        let mut files = tree_files(
            &repo,
            &first_parent_tree(&repo, &parents)?,
            &commit.tree().map_err(read_err)?,
        )?;

        if let Some(untracked) = parents.get(2) {
            let untracked = commit_tree(&repo, *untracked)?;
            let extra = tree_files(&repo, &repo.empty_tree(), &untracked)?;
            let seen: HashSet<String> = files.iter().map(|f| f.path.clone()).collect();
            files.extend(extra.into_iter().filter(|f| !seen.contains(&f.path)));
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));

        Ok(CommitDetail {
            id: entry.id,
            short_id: entry.short_id,
            subject: entry.message,
            body: String::new(),
            author: Person {
                name: author.name.to_string(),
                email: author.email.to_string(),
                time: entry.time,
            },
            committer: Person {
                name: committer.name.to_string(),
                email: committer.email.to_string(),
                time: entry.time,
            },
            parents: parents
                .first()
                .map(|p| vec![p.to_string()])
                .unwrap_or_default(),
            files,
        })
    }

    /// Diff of `path` inside `stash@{index}` (tracked or untracked `-u` file).
    ///
    /// # Errors
    /// [`Error::Refused`] when `index` doesn't exist; [`Error::Read`] when `path`
    /// is not in that stash.
    pub fn stash_file_diff(
        &self,
        index: usize,
        path: &str,
        ignore_whitespace: bool,
    ) -> Result<FileDiff, Error> {
        let entry = self.stash_entry(index)?;
        let repo = self.gix();
        let commit = find_commit(&repo, &entry.id)?;
        let parents: Vec<ObjectId> = commit.parent_ids().map(gix::Id::detach).collect();

        let new = blob_at(&repo, &commit, path)?;
        let old = match parents.first() {
            Some(p) => blob_at(&repo, &repo.find_commit(*p).map_err(read_err)?, path)?,
            None => None,
        };
        if old.is_some() || new.is_some() {
            return Ok(file_diff_in_repo(
                Some(self),
                path,
                old.as_deref(),
                new.as_deref(),
                ignore_whitespace,
            ));
        }
        if let Some(untracked_id) = parents.get(2) {
            let untracked_commit = repo.find_commit(*untracked_id).map_err(read_err)?;
            if let Some(blob) = blob_at(&repo, &untracked_commit, path)? {
                return Ok(file_diff_in_repo(
                    Some(self),
                    path,
                    None,
                    Some(&blob),
                    ignore_whitespace,
                ));
            }
        }
        Err(Error::Read(format!("{path} is not in stash@{{{index}}}")))
    }

    /// Paths in the working copy that [`Repo::stash_save`] will reset or remove.
    ///
    /// # Errors
    /// [`Error::Refused`] when there is nothing to stash.
    pub fn stash_save_paths(&self, include_untracked: bool) -> Result<Vec<String>, Error> {
        let paths: Vec<String> = self
            .status()?
            .entries
            .into_iter()
            .filter(|e| include_untracked || e.kind != EntryKind::Untracked)
            .map(|e| e.path)
            .collect();
        if paths.is_empty() {
            return Err(Error::Refused("no local changes to stash".into()));
        }
        Ok(paths)
    }

    /// Paths touched by `stash@{index}`, under the names they have now too, so
    /// [`Repo::stash_apply`] / [`Repo::stash_pop`] can snapshot them before writing.
    ///
    /// # Errors
    /// See [`Repo::stash_detail`]; git's error.
    pub fn stash_paths(&self, git: &GitCli, index: usize) -> Result<Vec<String>, Error> {
        let detail = self.stash_detail(index)?;
        let mut paths: Vec<String> = detail.files.into_iter().map(|f| f.path).collect();
        if let Some(base) = detail.parents.first() {
            let renamed = git.run(
                self.root(),
                &[
                    "diff",
                    "--name-status",
                    "-M",
                    "--diff-filter=R",
                    "-z",
                    base,
                    "HEAD",
                    "--",
                ],
                None,
            )?;
            let fields: Vec<&str> = renamed.split('\0').collect();
            let stashed: HashSet<String> = paths.iter().cloned().collect();
            for rename in fields.as_chunks::<3>().0 {
                if stashed.contains(rename[1]) {
                    paths.push(rename[2].to_owned());
                }
            }
        }
        Ok(paths)
    }

    /// Saves working-copy changes into a new stash.
    ///
    /// # Errors
    /// [`Error::Refused`] when git found nothing to stash; [`Error::Command`] with git's message.
    pub fn stash_save(
        &self,
        git: &GitCli,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), Error> {
        let mut args = vec!["stash", "push", "-q"];
        if include_untracked {
            args.push("--include-untracked");
        }
        let msg_flag = message_flag(message);
        args.extend(msg_flag.as_deref());
        self.making_a_stash(|| git.run(self.root(), &args, None).map(drop))
    }

    /// Runs `push`, which must add a stash: git exits with 0 when it found nothing to save.
    fn making_a_stash(&self, push: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        let tip = || -> Result<Option<ObjectId>, Error> {
            let repo = self.gix();
            let stash = repo.try_find_reference("refs/stash").map_err(read_err)?;
            Ok(stash.and_then(|r| r.try_id().map(gix::Id::detach)))
        };
        let before = tip()?;
        push()?;
        if tip()? == before {
            return Err(Error::Refused("git found nothing to stash".into()));
        }
        Ok(())
    }

    /// Saves only `paths`' changes, staged, unstaged or untracked, into a new stash.
    ///
    /// # Errors
    /// As [`Repo::stash_save`].
    pub fn stash_files(
        &self,
        git: &GitCli,
        message: Option<&str>,
        paths: &[String],
    ) -> Result<(), Error> {
        let mut args = vec!["stash", "push", "-q", "--include-untracked"];
        let msg_flag = message_flag(message);
        args.extend(msg_flag.as_deref());
        let staged = git.run(
            self.root(),
            &["diff", "--cached", "--name-only", "--no-renames", "-z"],
            None,
        )?;
        let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let others: Vec<&str> = staged
            .split('\0')
            .filter(|p| !p.is_empty() && !wanted.contains(p))
            .collect();
        if others.is_empty() {
            return self.making_a_stash(|| self.with_paths(git, &args, paths));
        }
        // git stashes everything staged whatever the paths: it works on an index without the rest.
        let scratch = Scratch::new(self, "stash")?;
        let index = scratch.path("index");
        fs::copy(self.gix().index_path(), &index).map_err(read_err)?;
        let env = [("GIT_INDEX_FILE", index.as_path())];
        self.with_paths_env(git, &["reset", "-q"], &others, &env)?;
        self.making_a_stash(|| self.with_paths_env(git, &args, paths, &env))?;
        self.with_paths(git, &["reset", "-q"], paths)
    }

    /// Applies `stash@{index}` to the working copy. Returns `Ok` even when the
    /// apply left conflict stages in the index so the op log can undo it.
    ///
    /// # Errors
    /// [`Error::Command`] when git refused before modifying anything.
    pub fn stash_apply(&self, git: &GitCli, index: usize) -> Result<(), Error> {
        let spec = format!("stash@{{{index}}}");
        self.run_stash_apply(git, &["stash", "apply", "-q", &spec])
    }

    /// Applies `stash@{index}` and removes it on a clean apply.
    ///
    /// # Errors
    /// [`Error::Command`] when git refused before modifying anything.
    pub fn stash_pop(&self, git: &GitCli, index: usize) -> Result<(), Error> {
        let spec = format!("stash@{{{index}}}");
        self.run_stash_apply(git, &["stash", "pop", "-q", &spec])
    }

    /// Pops `stash@{0}` with what was staged staged again.
    ///
    /// # Errors
    /// [`Error::Command`] when it doesn't apply cleanly; the stash is then kept.
    pub fn stash_put_back(&self, git: &GitCli) -> Result<(), Error> {
        git.run(self.root(), &["stash", "pop", "-q", "--index"], None)
            .map(drop)
    }

    /// Removes `stash@{index}` from the stash list.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn stash_drop(&self, git: &GitCli, index: usize) -> Result<(), Error> {
        let spec = format!("stash@{{{index}}}");
        git.run(self.root(), &["stash", "drop", "-q", &spec], None)
            .map(drop)
    }

    fn run_stash_apply(&self, git: &GitCli, args: &[&str]) -> Result<(), Error> {
        let had_conflicts = !self.conflicted_paths()?.is_empty();
        let (code, out, err) = git.run_status(self.root(), args, None)?;
        if code == 0 {
            return Ok(());
        }
        if !had_conflicts && !self.conflicted_paths()?.is_empty() {
            return Ok(());
        }
        Err(command_error(args, failure_message(&out, &err)))
    }
}

fn parse_reflog_line(
    repo: &gix::Repository,
    index: usize,
    line: &str,
) -> Result<Option<StashEntry>, Error> {
    let (meta, raw_msg) = match line.split_once('\t') {
        Some((m, msg)) => (m, msg),
        None => (line, ""),
    };
    let mut parts = meta.split_whitespace();
    let _old = parts.next();
    let Some(new_hex) = parts.next() else {
        return Ok(None);
    };
    let rest: Vec<&str> = parts.collect();
    let parsed_time = rest
        .len()
        .checked_sub(2)
        .and_then(|i| rest[i].parse::<i64>().ok());

    let Ok(oid) = ObjectId::from_hex(new_hex.as_bytes()) else {
        return Ok(None);
    };
    let Ok(commit) = repo.find_commit(oid) else {
        return Ok(None);
    };
    let parent_id = commit
        .parent_ids()
        .next()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let time = match parsed_time {
        Some(t) => t,
        None => {
            commit
                .author()
                .map_err(read_err)?
                .time()
                .map_err(read_err)?
                .seconds
        }
    };
    let (branch, message) = split_stash_message(raw_msg);
    Ok(Some(StashEntry {
        index,
        id: oid.to_string(),
        short_id: oid.to_hex_with_len(7).to_string(),
        message,
        branch,
        time,
        parent_id,
        left_for: None,
    }))
}

fn split_stash_message(raw: &str) -> (String, String) {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("On ")
        && let Some((branch, msg)) = rest.split_once(": ")
    {
        return (branch.to_owned(), msg.to_owned());
    }
    if let Some(rest) = raw.strip_prefix("WIP on ")
        && let Some((branch, _)) = rest.split_once(": ")
    {
        return (branch.to_owned(), raw.to_owned());
    }
    (String::new(), raw.to_owned())
}
