use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::{GitCli, command_error, failure_message};
use crate::repo::{EntryKind, Error, Repo, read_err};

/// Options for creating or amending a commit (spec §3.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitOptions {
    #[serde(default)]
    pub amend: bool,
    /// The commit an amend is meant for: refused once HEAD is another one.
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub signoff: bool,
    #[serde(default)]
    pub no_verify: bool,
    /// Commit even when it undoes earlier commits.
    #[serde(default)]
    pub undo_commits: bool,
}

/// The commit an amend would replace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HeadMessage {
    pub id: String,
    pub message: String,
}

/// How `git reset` moves HEAD, the index and the working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

/// Writes on the working copy, through the git CLI so hooks run.
impl Repo {
    /// Stages `paths` as they are on disk: changes, new files and deletions.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn stage(&self, git: &GitCli, paths: &[String]) -> Result<(), Error> {
        if paths.len() >= crate::prewarm::PREWARM_MIN
            && let Err(e) = crate::prewarm::prewarm_blobs(git, self, paths)
        {
            // Only a head start for `git add` below, which writes whatever is missing.
            eprintln!("gitgud: writing blobs ahead of git add failed, staging the slow way: {e}");
        }
        self.with_paths(git, &["add", "-A"], paths)
    }

    /// Puts `paths` in the index back to HEAD, leaving the work tree alone. On a
    /// branch with no commits yet, removes them from the index.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message, [`Error::Read`] when HEAD can't be read.
    pub fn unstage(&self, git: &GitCli, paths: &[String]) -> Result<(), Error> {
        let unborn = self.gix().head().map_err(read_err)?.is_unborn();
        if unborn {
            self.with_paths(git, &["rm", "--cached", "-f", "-r", "-q"], paths)
        } else {
            // Not `restore --staged`: it runs the post-checkout hook (git-lfs's: 1+ s).
            self.with_paths(git, &["reset", "-q"], paths)
        }
    }

    /// Commits the index with `message`. Hooks run; a failing hook fails the commit.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message: nothing staged, an empty message,
    /// a rejecting hook.
    pub fn commit(&self, git: &GitCli, message: &str) -> Result<(), Error> {
        self.commit_with(git, message, &CommitOptions::default())
    }

    /// Commits or amends the index with `message` and `options`.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn commit_with(
        &self,
        git: &GitCli,
        message: &str,
        options: &CommitOptions,
    ) -> Result<(), Error> {
        let mut args = vec!["commit", "-q", "--file=-"];
        if options.amend {
            if let Some(expected) = &options.expected
                && self
                    .head_commit_message()?
                    .is_none_or(|h| h.id != *expected)
            {
                return Err(Error::Refused(
                    "the last commit isn't the one Amend was ticked for: untick it and tick it again"
                        .into(),
                ));
            }
            args.push("--amend");
        }
        if options.signoff {
            args.push("--signoff");
        }
        if options.no_verify {
            args.push("--no-verify");
        }
        git.run(self.root(), &args, Some(message.as_bytes()))
            .map(drop)
    }

    /// HEAD's commit and full message, or `None` when HEAD is unborn.
    ///
    /// # Errors
    /// [`Error::Read`] when HEAD can't be read.
    pub fn head_commit_message(&self) -> Result<Option<HeadMessage>, Error> {
        let repo = self.gix();
        if repo.head().map_err(read_err)?.is_unborn() {
            return Ok(None);
        }
        let commit = repo.head_commit().map_err(read_err)?;
        let raw = commit.message_raw().map_err(read_err)?;
        Ok(Some(HeadMessage {
            id: commit.id.to_string(),
            message: raw.to_string().trim_end_matches('\n').to_owned(),
        }))
    }

    /// Resets the current branch to `target` with `mode`.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn reset(&self, git: &GitCli, target: &str, mode: ResetMode) -> Result<(), Error> {
        let target = crate::branches::reject_option_like(target, "target")?;
        let flag = match mode {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        };
        git.run(
            self.root(),
            &["reset", "-q", flag, "--end-of-options", target],
            None,
        )
        .map(drop)
    }

    /// Tracked work-tree paths a `--hard` reset to `target` can overwrite or delete.
    ///
    /// # Errors
    /// [`Error::Command`] when `target` doesn't resolve, or [`Error::Read`].
    pub fn reset_hard_paths(&self, git: &GitCli, target: &str) -> Result<Vec<String>, Error> {
        self.with_tracked_changes(self.checkout_rev_paths(git, target)?)
    }

    /// `paths` and every tracked file with local changes: what git overwrites when it
    /// throws an operation in progress or local work away.
    ///
    /// # Errors
    /// [`Error::Read`] when the status can't be read.
    pub fn with_tracked_changes(&self, mut paths: Vec<String>) -> Result<Vec<String>, Error> {
        for entry in self.status()?.entries {
            if entry.kind != EntryKind::Untracked {
                paths.push(entry.path);
            }
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Returns true if a git commit-graph file is present.
    #[must_use]
    pub fn has_commit_graph(&self) -> bool {
        let objects_info = self.gix().common_dir().join("objects/info");
        objects_info.join("commit-graph").is_file()
            || objects_info
                .join("commit-graphs/commit-graph-chain")
                .is_file()
    }

    /// Writes a reachable changed-paths commit-graph (`git commit-graph write`).
    ///
    /// # Errors
    /// [`Error::Command`] on failure.
    pub fn write_commit_graph(&self, git: &GitCli) -> Result<(), Error> {
        git.run(
            self.root(),
            &["commit-graph", "write", "--reachable", "--changed-paths"],
            None,
        )
        .map(drop)
    }

    /// Adds commits the commit-graph doesn't cover yet as a new layer (`--split`; git merges
    /// layers by itself), writing the whole file when there is none. Quiet, never prompts.
    ///
    /// # Errors
    /// [`Error::Command`] on failure.
    pub fn update_commit_graph(&self, git: &GitCli) -> Result<(), Error> {
        git.run_background(
            self.root(),
            &[
                "commit-graph",
                "write",
                "--reachable",
                "--changed-paths",
                "--split",
            ],
        )
        .map(drop)
    }

    /// Commits reachable from `tip_ref` (e.g. `origin/main`) that are not in `exclude_ref` (e.g. `HEAD`).
    /// Returns an empty list if either ref does not resolve.
    ///
    /// # Errors
    /// [`Error::Read`] when commits cannot be traversed.
    pub fn commits_only_in(
        &self,
        tip_ref: &str,
        exclude_ref: &str,
        limit: usize,
    ) -> Result<Vec<String>, Error> {
        let repo = self.gix();
        let Some(tip) = resolve_oid(&repo, tip_ref)? else {
            return Ok(Vec::new());
        };
        let Some(exclude) = resolve_oid(&repo, exclude_ref)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for info in crate::repo::rev_walk_excluding(&repo, tip, [exclude])?.take(limit) {
            out.push(info?.id.to_string());
        }
        Ok(out)
    }

    /// Refreshes index stat info (`git update-index -q --refresh`) after bulk IDE/Unity file touches.
    ///
    /// # Errors
    /// [`Error::Command`] when git fails with an unexpected status code.
    pub fn refresh_index(&self, git: &GitCli) -> Result<(), Error> {
        let args = ["update-index", "-q", "--refresh"];
        let (code, stdout, stderr) = git.run_status(self.root(), &args, None)?;
        if code == 0 || code == 1 {
            Ok(())
        } else {
            Err(command_error(&args, failure_message(&stdout, &stderr)))
        }
    }

    /// Runs `git <args>` on `paths`; does nothing for none.
    pub(crate) fn with_paths<P: AsRef<str>>(
        &self,
        git: &GitCli,
        args: &[&str],
        paths: &[P],
    ) -> Result<(), Error> {
        self.with_paths_env(git, args, paths, &[])
    }

    /// As [`Repo::with_paths`], with extra environment variables.
    pub(crate) fn with_paths_env<P: AsRef<str>>(
        &self,
        git: &GitCli,
        args: &[&str],
        paths: &[P],
        env: &[(&str, &Path)],
    ) -> Result<(), Error> {
        if paths.is_empty() {
            return Ok(());
        }
        // Literal pathspecs from stdin: no glob surprises, no command-line limit.
        let mut full = vec!["--literal-pathspecs"];
        full.extend_from_slice(args);
        full.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        let paths: Vec<&str> = paths.iter().map(AsRef::as_ref).collect();
        let stdin = paths.join("\0");
        git.run_env(self.root(), &full, Some(stdin.as_bytes()), env)
            .map(drop)
    }
}

fn resolve_oid(repo: &gix::Repository, spec: &str) -> Result<Option<gix::ObjectId>, Error> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed == "HEAD" {
        return Ok(repo.head_id().ok().map(gix::Id::detach));
    }
    let candidates = [
        trimmed.to_owned(),
        format!("refs/heads/{trimmed}"),
        format!("refs/tags/{trimmed}"),
        format!("refs/remotes/{trimmed}"),
    ];
    let mut seen = HashSet::new();
    for name in candidates {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Ok(Some(mut r)) = repo.try_find_reference(&name)
            && let Ok(oid) = r.peel_to_id()
        {
            return Ok(Some(oid.detach()));
        }
    }
    if let Ok(oid) = gix::ObjectId::from_hex(trimmed.as_bytes()) {
        return Ok(Some(oid));
    }
    Ok(repo
        .rev_parse_single(trimmed)
        .ok()
        .and_then(|id| id.object().ok())
        .and_then(|obj| obj.peel_to_commit().ok())
        .map(|commit| commit.id))
}
