use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::PathBuf;

use gix::bstr::BStr;
use serde::{Deserialize, Serialize};

use crate::branches::reject_option_like;
use crate::cli::{GitCli, command_error, failure_message};
use crate::diff::is_binary;
use crate::lfs::{lfs_is_hydrated, parse_lfs_pointer};
use crate::repo::{Error, Repo, read_err};
use crate::state_file::StateFile;
use crate::unity_scan::is_unity_yaml_path;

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

/// Conflict markers this long never occur in real files, so content that
/// itself contains `<<<<<<<` can't confuse the parser.
const MARKER: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConflictKind {
    UnityYaml,
    Code,
    /// LFS or other binary content, or one side deleted the file: pick a side.
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Conflict {
    pub path: String,
    pub kind: ConflictKind,
    /// Stored in git LFS.
    #[serde(default)]
    pub lfs: bool,
    /// Staged since the merge stopped.
    pub resolved: bool,
    /// How gitgud resolved it ("keep theirs", "use both"...), for the merge message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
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

/// Side of a conflict to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename = "MergeSide", rename_all = "camelCase")]
pub enum Side {
    Yours,
    Theirs,
}

/// The three versions of a conflicted text file, as git's merge chunks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ConflictText {
    pub chunks: Vec<Chunk>,
    /// Whether the merged file ends with a newline.
    pub final_newline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Chunk {
    /// Lines both sides agree on (or one side changed cleanly).
    Same { lines: Vec<String> },
    Conflict {
        yours: Vec<String>,
        base: Vec<String>,
        theirs: Vec<String>,
    },
}

/// One side of a conflict as the side picker shows it; `None` sides were deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SideInfo {
    /// Bytes of the real content (an LFS pointer's `size`).
    pub size: u64,
    pub lfs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
    pub hydrated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ConflictSides {
    pub yours: Option<SideInfo>,
    pub theirs: Option<SideInfo>,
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

    /// The conflicted text file `path` chunked by git's own merge (`merge-file
    /// --diff3` over the three index stages).
    ///
    /// # Errors
    /// [`Error::NotText`] when `path` isn't a text file with both sides; [`Error::Refused`]
    /// when it isn't conflicted.
    pub fn conflict_text(&self, git: &GitCli, path: &str) -> Result<ConflictText, Error> {
        let [base, yours, theirs] = self.stages(path)?;
        let (Some(yours), Some(theirs)) = (yours, theirs) else {
            return Err(Error::NotText(format!("{path} was deleted on one side")));
        };
        let base = base.unwrap_or_default();
        if is_binary(&yours) || is_binary(&theirs) || is_binary(&base) {
            return Err(Error::NotText(format!("{path} is binary")));
        }
        let dir = crate::repo::Scratch::new(self, "merge-file")?;
        let (y, b, t) = (
            dir.write("yours", &yours)?,
            dir.write("base", &base)?,
            dir.write("theirs", &theirs)?,
        );
        let marker = format!("--marker-size={MARKER}");
        let args = [
            "merge-file",
            "-p",
            "--diff3",
            marker.as_str(),
            "-L",
            "yours",
            "-L",
            "base",
            "-L",
            "theirs",
            &y,
            &b,
            &t,
        ];
        let (code, out, err) = git.run_status_bytes(self.root(), &args, None)?;
        let form = TextForm::of(&[&base, &yours, &theirs]);
        let out = form.decode(&out);
        if !(0..=127).contains(&code) {
            return Err(command_error(&args, failure_message(&out, &err)));
        }
        Ok(ConflictText {
            final_newline: out.ends_with('\n'),
            chunks: parse_merge_file(&out),
        })
    }

    /// Resolves `path` with `content` already in work-tree form (an LFS file's own bytes),
    /// written as is and staged, so only git's clean filter runs.
    ///
    /// # Errors
    /// [`Error::Read`] / [`Error::Command`] when writing or staging fails.
    pub fn resolve_with_worktree(
        &self,
        git: &GitCli,
        path: &str,
        content: &str,
    ) -> Result<(), Error> {
        self.stages(path)?;
        let dest = self.root().join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(read_err)?;
        }
        fs::write(dest, content).map_err(read_err)?;
        git.run(
            self.root(),
            &["--literal-pathspecs", "add", "--", path],
            None,
        )
        .map(drop)
    }

    /// Resolves `path` with `content` (git form; a lone `\n` gets back the `\r\n`
    /// the conflicting sides use, and the bytes their encoding had, see
    /// [`TextForm`]): written through the work-tree filters (autocrlf...) and staged.
    ///
    /// # Errors
    /// [`Error::Read`] / [`Error::Command`] when writing or staging fails,
    /// [`Error::Refused`] when `content` has characters the file's encoding lacks.
    pub fn resolve_with(&self, git: &GitCli, path: &str, content: &str) -> Result<(), Error> {
        use gix::filter::plumbing::driver::apply::Delay;
        use gix::filter::plumbing::pipeline::convert::to_worktree::Options;
        // Only conflicted index paths: never a path outside the work tree.
        let stages = self.stages(path)?;
        let sides: Vec<&[u8]> = stages.iter().flatten().map(Vec::as_slice).collect();
        let content = TextForm::of(&sides).encode(path, content)?;
        let repo = self.gix();
        let (mut pipeline, _index) = repo.filter_pipeline(None).map_err(read_err)?;
        let options = Options {
            can_delay: Delay::Forbid,
            ..Options::default()
        };
        let mut converted = pipeline
            .convert_to_worktree(&content, BStr::new(path), options)
            .map_err(read_err)?;
        let mut out = Vec::new();
        converted.read_to_end(&mut out).map_err(read_err)?;
        let dest = self.root().join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(read_err)?;
        }
        fs::write(dest, out).map_err(read_err)?;
        git.run(
            self.root(),
            &["--literal-pathspecs", "add", "--", path],
            None,
        )
        .map(drop)
    }

    /// Resolves `path` by keeping one side whole (a deletion stays a deletion).
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn resolve_side(&self, git: &GitCli, path: &str, side: Side) -> Result<(), Error> {
        let [_, yours, theirs] = self.stages(path)?;
        let kept = match side {
            Side::Yours => yours,
            Side::Theirs => theirs,
        };
        let root = self.root();
        if kept.is_none() {
            return git
                .run(root, &["--literal-pathspecs", "rm", "-q", "--", path], None)
                .map(drop);
        }
        let flag = match side {
            Side::Yours => "--ours",
            Side::Theirs => "--theirs",
        };
        git.run(
            root,
            &["--literal-pathspecs", "checkout", flag, "--", path],
            None,
        )?;
        git.run(root, &["--literal-pathspecs", "add", "--", path], None)
            .map(drop)
    }

    /// Size and LFS hydration metadata of each side of conflicted `path`, for picking one.
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` isn't conflicted.
    pub fn conflict_sides(&self, path: &str) -> Result<ConflictSides, Error> {
        let [_, yours, theirs] = self.stages(path)?;
        Ok(ConflictSides {
            yours: yours.as_deref().map(|b| side_info(self, b)),
            theirs: theirs.as_deref().map(|b| side_info(self, b)),
        })
    }

    pub fn git_dir(&self) -> PathBuf {
        self.gix().git_dir().to_owned()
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

    /// Paths with conflict stages in the index, sorted.
    pub fn conflicted_paths(&self) -> Result<Vec<String>, Error> {
        let index = self.cached_index()?;
        let mut paths: Vec<String> = index
            .entries()
            .iter()
            .filter(|e| e.stage_raw() != 0)
            .map(|e| e.path(&index).to_string())
            .collect();
        paths.dedup();
        Ok(paths)
    }

    /// Stage 1–3 OIDs of a conflicted path from the cached index.
    pub fn stage_oids(&self, path: &str) -> Result<[Option<gix::ObjectId>; 3], Error> {
        let index = self.cached_index()?;
        let mut out = [None, None, None];
        let entries = index.entry_range(path.into()).unwrap_or_default();
        for e in &index.entries()[entries] {
            let stage = e.stage_raw();
            if (1..=3).contains(&stage) {
                out[stage as usize - 1] = Some(e.id);
            }
        }
        if out.iter().all(Option::is_none) {
            return Err(Error::Refused(format!("{path} is not conflicted")));
        }
        Ok(out)
    }

    /// Base, yours and theirs (stages 1–3) of a conflicted path; `None` where absent.
    pub fn stages(&self, path: &str) -> Result<[Option<Vec<u8>>; 3], Error> {
        let repo = self.gix();
        let oids = self.stage_oids(path)?;
        let mut out = [None, None, None];
        for (slot, oid) in out.iter_mut().zip(oids) {
            if let Some(id) = oid {
                *slot = Some(repo.find_blob(id).map_err(read_err)?.take_data());
            }
        }
        Ok(out)
    }

    pub(crate) fn classify(&self, paths: &[String]) -> Result<Vec<Conflict>, Error> {
        let lfs = self.lfs_paths(paths)?;
        let repo = self.gix();
        let index = self.cached_index()?;
        let mut stage_oids: HashMap<String, [Option<gix::ObjectId>; 3]> = HashMap::new();
        for e in index.entries() {
            let stage = e.stage_raw();
            if (1..=3).contains(&stage) {
                let p = e.path(&index).to_string();
                let slot = stage_oids.entry(p).or_insert([None, None, None]);
                slot[stage as usize - 1] = Some(e.id);
            }
        }

        let mut conflicts = Vec::with_capacity(paths.len());
        for path in paths {
            let stages = stage_oids
                .get(path.as_str())
                .filter(|s| s.iter().any(Option::is_some))
                .ok_or_else(|| Error::Refused(format!("{path} is not conflicted")))?;
            let [_, yours_oid, theirs_oid] = *stages;
            let one_side_deleted = yours_oid.is_none() || theirs_oid.is_none();
            let unity = is_unity_yaml_path(path);
            let is_binary_side = |oid: Option<gix::ObjectId>| -> Result<bool, Error> {
                let Some(oid) = oid else {
                    return Ok(false);
                };
                let blob = repo.find_blob(oid).map_err(read_err)?;
                Ok(is_binary(&blob.data))
            };
            let lfs = lfs.contains(path);
            let kind = if lfs
                || one_side_deleted
                || is_binary_side(yours_oid)?
                || is_binary_side(theirs_oid)?
            {
                ConflictKind::Binary
            } else if unity {
                ConflictKind::UnityYaml
            } else {
                ConflictKind::Code
            };
            conflicts.push(Conflict {
                path: path.clone(),
                kind,
                lfs,
                resolved: false,
                how: None,
            });
        }
        conflicts.sort_by(|a, b| {
            kind_order(a.kind)
                .cmp(&kind_order(b.kind))
                .then(a.path.cmp(&b.path))
        });
        Ok(conflicts)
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

    pub(crate) fn ensure_no_conflicts(&self) -> Result<(), Error> {
        let left = self.conflicted_paths()?;
        if !left.is_empty() {
            return Err(Error::Refused(format!(
                "{} file(s) still conflicted",
                left.len()
            )));
        }
        Ok(())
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

pub(crate) fn mark_resolved(conflicts: &mut [Conflict], now: &[String]) {
    let now: HashSet<&String> = now.iter().collect();
    for c in conflicts {
        c.resolved = !now.contains(&c.path);
        if !c.resolved {
            c.how = None;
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

pub(crate) fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

/// Unity first, then code, then binaries (R4-A list order).
fn kind_order(kind: ConflictKind) -> u8 {
    match kind {
        ConflictKind::UnityYaml => 0,
        ConflictKind::Code => 1,
        ConflictKind::Binary => 2,
    }
}

fn side_info(repo: &Repo, data: &[u8]) -> SideInfo {
    if let Some((oid, size)) = parse_lfs_pointer(data) {
        let hydrated = lfs_is_hydrated(repo, &oid);
        return SideInfo {
            size,
            lfs: true,
            oid: Some(oid),
            hydrated,
        };
    }
    SideInfo {
        size: data.len() as u64,
        lfs: false,
        oid: None,
        hydrated: true,
    }
}

/// How a conflicted file's text maps to bytes, so the resolved text is written
/// back as the sides had it: line ends (`\r\n` when most lines of the sides use
/// it) and encoding (UTF-8, else one character per byte, which keeps any 8-bit
/// encoding exact).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextForm {
    crlf: bool,
    bytes: bool,
}

impl TextForm {
    pub(crate) fn of(sides: &[&[u8]]) -> Self {
        let (mut crlf, mut lf) = (0usize, 0usize);
        for side in sides {
            for line in side.split_inclusive(|b| *b == b'\n') {
                if line.ends_with(b"\r\n") {
                    crlf += 1;
                } else if line.ends_with(b"\n") {
                    lf += 1;
                }
            }
        }
        Self {
            crlf: crlf > lf,
            bytes: sides.iter().any(|s| std::str::from_utf8(s).is_err()),
        }
    }

    /// `merge-file`'s output as text: lines lose `\r` later, in [`parse_merge_file`].
    pub(crate) fn decode(self, out: &[u8]) -> String {
        if self.bytes {
            out.iter().map(|&b| char::from(b)).collect()
        } else {
            String::from_utf8_lossy(out).into_owned()
        }
    }

    pub(crate) fn encode(self, path: &str, text: &str) -> Result<Vec<u8>, Error> {
        let text = if self.crlf {
            let mut out = String::with_capacity(text.len() + text.len() / 32);
            let mut prev = '\0';
            for c in text.chars() {
                if c == '\n' && prev != '\r' {
                    out.push('\r');
                }
                out.push(c);
                prev = c;
            }
            std::borrow::Cow::Owned(out)
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        if !self.bytes {
            return Ok(text.into_owned().into_bytes());
        }
        text.chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect::<Option<Vec<u8>>>()
            .ok_or_else(|| {
                Error::Refused(format!(
                    "{path} isn't UTF-8, so it can only hold the characters it already uses"
                ))
            })
    }
}

/// Splits `git merge-file --diff3` output (with [`MARKER`]-long markers) into
/// chunks. Line texts lose their line ending.
pub fn parse_merge_file(text: &str) -> Vec<Chunk> {
    let open = "<".repeat(MARKER);
    let base_mark = "|".repeat(MARKER);
    let mid = "=".repeat(MARKER);
    let close = ">".repeat(MARKER);
    let is = |line: &str, m: &str| line == m || line.starts_with(&format!("{m} "));

    let mut chunks = Vec::new();
    let mut same: Vec<String> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !is(line, &open) {
            same.push(line.to_owned());
            continue;
        }
        if !same.is_empty() {
            chunks.push(Chunk::Same {
                lines: std::mem::take(&mut same),
            });
        }
        let (mut yours, mut base, mut theirs) = (Vec::new(), Vec::new(), Vec::new());
        let mut part = 0;
        for l in lines.by_ref() {
            if is(l, &base_mark) {
                part = 1;
            } else if is(l, &mid) {
                part = 2;
            } else if is(l, &close) {
                break;
            } else {
                [&mut yours, &mut base, &mut theirs][part].push(l.to_owned());
            }
        }
        chunks.push(Chunk::Conflict {
            yours,
            base,
            theirs,
        });
    }
    if !same.is_empty() {
        chunks.push(Chunk::Same { lines: same });
    }
    chunks
}
