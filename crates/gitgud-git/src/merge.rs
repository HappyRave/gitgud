use std::fs;

use serde::{Deserialize, Serialize};

use crate::branches::reject_option_like;
use crate::cli::{GitCli, command_error, failure_message};
use crate::conflicts::mark_resolved;
pub use crate::conflicts::{Chunk, Conflict, ConflictKind, ConflictSides, ConflictText, Side};
use crate::repo::{Error, Repo, read_err};
use crate::state_file::StateFile;

/// A property changed by both sides or unpredictably resolved during Smart Merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VerifyItem {
    pub file_id: String,
    pub object_name: String,
    pub property: String,
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub merged: Option<String>,
    pub confirmed: bool,
}

/// A property modified on only one side and cleanly kept by Smart Merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AutoMergedItem {
    pub file_id: String,
    pub object_name: String,
    pub property: String,
    pub side: String,
    pub value: Option<String>,
}

/// Per-file Smart Merge verification summary kept in `.git/gitgud/merge.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityMergeFile {
    pub path: String,
    pub verify: Vec<VerifyItem>,
    pub auto_merged: Vec<AutoMergedItem>,
}

/// A merge that stopped on conflicts and waits to be committed or aborted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MergeState {
    /// The branch being merged in, when gitgud started the merge.
    pub theirs: Option<String>,
    /// The prefilled commit message: git's `MERGE_MSG` without comment lines, then how
    /// each conflict was resolved.
    pub message: String,
    /// Every file the merge stopped on, in list order (kind, then path).
    pub conflicts: Vec<Conflict>,
    /// Unity Smart Merge per-property verification summary (v1.0).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unity_verify: Vec<UnityMergeFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MergeOutcome {
    /// Merged and committed (or fast-forwarded).
    Merged,
    /// Stopped on conflicts; see [`Repo::merge_state`].
    Conflicts,
}

/// What gitgud remembers about a merge it started: `.git/gitgud/merge.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Started {
    /// The merge this describes; a different `MERGE_HEAD` means it ended outside gitgud.
    #[serde(default)]
    merge_head: String,
    theirs: String,
    conflicts: Vec<Conflict>,
    #[serde(default)]
    unity_verify: Vec<UnityMergeFile>,
}

impl Repo {
    /// Files that merging `branch` into HEAD would leave conflicted, without
    /// touching anything (`git merge-tree`).
    ///
    /// # Errors
    /// [`Error::Command`] when git can't compute the merge.
    pub fn predict_merge(&self, git: &GitCli, branch: &str) -> Result<Vec<String>, Error> {
        let branch = reject_option_like(branch, "branch")?;
        self.merge_conflicts(git, None, "HEAD", branch)
    }

    /// The paths `git merge-tree --write-tree` finds conflicted when merging `theirs`
    /// into `ours` over `base` (else their merge base). Writes only objects.
    ///
    /// # Errors
    /// [`Error::Command`] when git can't compute the merge.
    pub(crate) fn merge_conflicts(
        &self,
        git: &GitCli,
        base: Option<&str>,
        ours: &str,
        theirs: &str,
    ) -> Result<Vec<String>, Error> {
        let ours = reject_option_like(ours, "revision")?;
        let theirs = reject_option_like(theirs, "revision")?;
        let base_arg = match base {
            Some(b) => Some(format!(
                "--merge-base={}",
                reject_option_like(b, "merge base")?
            )),
            None => None,
        };
        let mut args = vec![
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
        ];
        args.extend(base_arg.as_deref());
        args.extend(["--end-of-options", ours, theirs]);
        let (code, out, err) = git.run_status(self.root(), &args, None)?;
        match code {
            0 => Ok(Vec::new()),
            // First record is the tree id; then the conflicted paths.
            1 => Ok(out
                .split('\0')
                .filter(|p| !p.is_empty())
                .skip(1)
                .map(str::to_owned)
                .collect()),
            _ => Err(command_error(&args, failure_message(&out, &err))),
        }
    }

    /// Files a merge of `branch` may rewrite: what changed on its side since the
    /// merge base. The op log snapshots exactly these.
    ///
    /// # Errors
    /// [`Error::Command`] for an unknown branch or unrelated histories.
    pub fn merge_paths(&self, git: &GitCli, branch: &str) -> Result<Vec<String>, Error> {
        let branch = reject_option_like(branch, "branch")?;
        let range = format!("HEAD...{branch}");
        let out = git.run(
            self.root(),
            &["diff", "--name-only", "--no-renames", "-z", &range, "--"],
            None,
        )?;
        Ok(out
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Merges `branch` into the current branch. A clean merge commits at once
    /// (hooks run); a conflicted one stops with the files to resolve.
    ///
    /// # Errors
    /// [`Error::Refused`] when a merge is already in progress, or git's error
    /// (local changes in the way, unknown branch).
    pub fn merge(&self, git: &GitCli, branch: &str) -> Result<MergeOutcome, Error> {
        self.ensure_idle()?;
        let branch = reject_option_like(branch, "branch")?;
        let args = [
            "merge",
            "--no-edit",
            "--no-stat",
            "--no-autostash",
            "--end-of-options",
            branch,
        ];
        let (code, out, err) = git.run_status(self.root(), &args, None)?;
        if code == 0 {
            return Ok(MergeOutcome::Merged);
        }
        let Some(merge_head) = self.merge_head()? else {
            // Refused before starting: nothing changed.
            return Err(command_error(&args, failure_message(&out, &err)));
        };
        let paths = self.conflicted_paths()?;
        if paths.is_empty() {
            // Merged cleanly but a hook refused the commit: put things back and say why.
            git.run(self.root(), &["merge", "--abort"], None)?;
            return Err(command_error(&args, failure_message(&out, &err)));
        }
        let conflicts = self.classify(&paths)?;
        let started = Started {
            merge_head,
            theirs: branch.to_owned(),
            conflicts,
            unity_verify: Vec::new(),
        };
        self.merge_record().save(&started)?;
        Ok(MergeOutcome::Conflicts)
    }

    /// The merge in progress, if any (started by gitgud or not).
    ///
    /// # Errors
    /// [`Error::Read`] when the index or git's merge files can't be read.
    pub fn merge_state(&self) -> Result<Option<MergeState>, Error> {
        let Some(merge_head) = self.merge_head()? else {
            return Ok(None);
        };
        let now: Vec<String> = self.conflicted_paths()?;
        let started = self.merge_started(&merge_head)?;
        let mut conflicts = match &started {
            Some(s) => s.conflicts.clone(),
            None => self.classify(&now)?,
        };
        mark_resolved(&mut conflicts, &now);
        let (theirs, unity_verify) = match started {
            Some(s) => (Some(s.theirs).filter(|t| !t.is_empty()), s.unity_verify),
            None => (None, Vec::new()),
        };
        let message = merge_message(self.read_merge_msg()?, &conflicts);
        Ok(Some(MergeState {
            theirs,
            message,
            conflicts,
            unity_verify,
        }))
    }

    /// Gives up the merge in progress: back to HEAD as it was (`git merge --abort`).
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn merge_abort(&self, git: &GitCli) -> Result<(), Error> {
        git.run(self.root(), &["merge", "--abort"], None)?;
        self.forget_merge()
    }

    /// Commits the resolved merge with `message`.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are still conflicted or Smart Merge items
    /// wait for confirmation, or git's error.
    pub fn merge_commit(&self, git: &GitCli, message: &str) -> Result<(), Error> {
        let Some(merge_head) = self.merge_head()? else {
            return Err(Error::Refused("no merge is in progress".into()));
        };
        self.ensure_no_conflicts()?;
        if let Some(started) = self.merge_started(&merge_head)? {
            let unconfirmed: usize = started
                .unity_verify
                .iter()
                .flat_map(|f| &f.verify)
                .filter(|v| !v.confirmed)
                .count();
            if unconfirmed > 0 {
                return Err(Error::Refused(format!(
                    "{unconfirmed} Smart Merge change(s) still need verification before committing"
                )));
            }
        }
        self.commit(git, message)?;
        self.forget_merge()
    }

    /// Runs `run` over unresolved Unity YAML conflicts, recording per-property verification
    /// items into `.git/gitgud/merge.json`.
    ///
    /// # Errors
    /// [`Error::Refused`] if no merge is in progress, or [`Error::Read`] / [`Error::Command`].
    pub fn remerge_unity_files_with(
        &self,
        mut run: impl FnMut(&str, &[u8], &[u8], &[u8]) -> Result<Option<UnityMergeFile>, Error>,
    ) -> Result<usize, Error> {
        let Some(merge_head) = self.merge_head()? else {
            return Err(Error::Refused("no merge is in progress".into()));
        };
        let now = self.conflicted_paths()?;
        let mut started = match self.merge_started(&merge_head)? {
            Some(started) => started,
            None => Started {
                merge_head: merge_head.clone(),
                theirs: String::new(),
                conflicts: self.classify(&now)?,
                unity_verify: Vec::new(),
            },
        };

        let mut merged_count = 0usize;
        let unity_paths: Vec<String> = started
            .conflicts
            .iter()
            .filter(|c| c.kind == ConflictKind::UnityYaml && now.contains(&c.path))
            .map(|c| c.path.clone())
            .collect();

        for path in unity_paths {
            let [base, ours, theirs] = self.stages(&path)?;
            let (Some(ours), Some(theirs)) = (ours, theirs) else {
                continue;
            };
            let base = base.unwrap_or_default();
            if let Some(umf) = run(&path, &base, &ours, &theirs)? {
                started.unity_verify.retain(|f| f.path != path);
                if !umf.verify.is_empty() || !umf.auto_merged.is_empty() {
                    started.unity_verify.push(umf);
                }
                merged_count += 1;
            }
        }

        self.merge_record().save(&started)?;
        Ok(merged_count)
    }

    /// What gitgud recorded about the merge in progress (`.git/gitgud/merge.json`),
    /// `None` when it didn't start this merge.
    ///
    /// # Errors
    /// [`Error::Read`] when the record exists but can't be read: the Smart Merge
    /// items it holds must not be skipped silently.
    fn merge_started(&self, merge_head: &str) -> Result<Option<Started>, Error> {
        Ok(self
            .merge_record()
            .load::<Started>()?
            .filter(|s| s.merge_head == merge_head))
    }

    /// Remembers how `path` was resolved in the record of the merge, rebase step or
    /// cherry-pick / revert gitgud stopped on, for the conflict list and the merge message.
    /// A record of an older stop is ignored when read, so writing to it does no harm.
    ///
    /// # Errors
    /// A record can't be read or written.
    pub fn note_resolved(&self, path: &str, how: &str) -> Result<(), Error> {
        for name in ["merge.json", "rebase.json", "sequencer.json"] {
            let record = StateFile::new(self, name);
            let Some(mut started) = record.load::<serde_json::Value>()? else {
                continue;
            };
            let conflict = started["conflicts"]
                .as_array_mut()
                .and_then(|list| list.iter_mut().find(|c| c["path"] == path));
            if let Some(c) = conflict {
                c["how"] = how.into();
                record.save(&started)?;
            }
        }
        Ok(())
    }

    /// Marks Smart Merge verification items confirmed or unconfirmed on `path`.
    ///
    /// # Errors
    /// [`Error::Refused`] when no matching merge or verification entry exists.
    pub fn confirm_unity_verify(
        &self,
        path: &str,
        file_id: Option<&str>,
        property: Option<&str>,
        confirmed: bool,
    ) -> Result<(), Error> {
        let Some(merge_head) = self.merge_head()? else {
            return Err(Error::Refused("no merge is in progress".into()));
        };
        let Some(mut started) = self.merge_started(&merge_head)? else {
            return Err(Error::Refused(
                "no Smart Merge verification data for this merge".into(),
            ));
        };
        let mut updated = 0usize;
        for file in &mut started.unity_verify {
            if file.path != path {
                continue;
            }
            for item in &mut file.verify {
                let id_match = file_id.is_none_or(|id| item.file_id == id);
                let prop_match = property.is_none_or(|p| item.property == p);
                if id_match && prop_match {
                    item.confirmed = confirmed;
                    updated += 1;
                }
            }
        }
        if updated == 0 {
            return Err(Error::Refused(format!(
                "no Smart Merge verification item matched {path}"
            )));
        }
        self.merge_record().save(&started)
    }

    fn merge_record(&self) -> StateFile {
        StateFile::new(self, "merge.json")
    }

    fn forget_merge(&self) -> Result<(), Error> {
        self.merge_record().forget()
    }

    pub(crate) fn merge_head(&self) -> Result<Option<String>, Error> {
        match fs::read_to_string(self.git_dir().join("MERGE_HEAD")) {
            Ok(s) => Ok(Some(s.trim().to_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(read_err(e)),
        }
    }

    pub(crate) fn read_merge_msg(&self) -> Result<String, Error> {
        let msg = match fs::read_to_string(self.git_dir().join("MERGE_MSG")) {
            Ok(msg) => msg,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(read_err(e)),
        };
        Ok(msg
            .lines()
            .filter(|l| !l.starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned())
    }

    pub(crate) fn merge_base(
        &self,
        git: &GitCli,
        a: &str,
        b: &str,
    ) -> Result<Option<String>, Error> {
        let a = reject_option_like(a, "revision")?;
        let b = reject_option_like(b, "revision")?;
        let (code, out, err) =
            git.run_status(self.root(), &["merge-base", "--end-of-options", a, b], None)?;
        match code {
            0 => Ok(Some(out.trim().to_owned())),
            1 => Ok(None),
            _ => Err(Error::Read(format!(
                "git merge-base failed: {}",
                failure_message(&out, &err)
            ))),
        }
    }
}

/// git's merge message, then how each conflict was resolved.
fn merge_message(git_message: String, conflicts: &[Conflict]) -> String {
    if conflicts.is_empty() {
        return git_message;
    }
    let mut out = git_message;
    out.push_str("\n\nConflicts resolved:");
    for c in conflicts {
        let how = c.how.as_deref().unwrap_or("resolved");
        out.push_str(&format!("\n- {}: {how}", c.path));
    }
    out
}
