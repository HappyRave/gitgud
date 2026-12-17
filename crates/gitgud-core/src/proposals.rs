use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gix::ObjectId;
use gix::bstr::BStr;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::diff::{FileDiff, Hunk, LineKind, is_binary};
use crate::lfs;
use crate::paths::work_tree_path;
use crate::repo::{EntryKind, Error, Head, Repo, Scratch, Status, read_err};
use crate::unity::{MetaIssueKind, check_meta_issues, expand_meta_pairs, find_unity_root};
use crate::worktree::{HunkHeader, Side, remove_worktree_path};

pub use crate::agent_setup::{
    agent_setup_rel_path, agent_setup_text, claude_stop_hook_snippet, run_agent_hook,
    write_agent_setup, write_claude_stop_hook,
};
pub use crate::worktrees::{WorktreeInfo, list_worktrees, propose_from_worktree};

const PROPOSAL_REF_PREFIX: &str = "refs/gitgud/proposals/";
static PROPOSAL_SEQ: AtomicU64 = AtomicU64::new(0);

/// Current review state of an agent proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ProposalStatus {
    Pending,
    ChangesRequested,
    Approved,
    Rejected,
    Withdrawn,
}

/// Review note attached to a proposal (typically when changes are requested).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposalComment {
    pub id: String,
    pub author: String,
    pub text: String,
    pub path: Option<String>,
    pub time: i64,
}

/// Automatic safety or Unity-specific risk flag computed by `gitgud-core` (never self-reported by agents).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RiskFlag {
    pub kind: String,
    pub path: String,
    pub detail: String,
}

/// Summary and full review metadata for one stored agent proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposalSummary {
    pub id: String,
    pub commit_id: String,
    pub short_commit: String,
    pub base_id: String,
    pub message: String,
    pub why: String,
    pub agent: String,
    pub status: ProposalStatus,
    pub created_at: i64,
    pub updated_at: i64,
    pub files: Vec<String>,
    pub risk_flags: Vec<RiskFlag>,
    pub comments: Vec<ProposalComment>,
    #[serde(default)]
    pub head_moved: bool,
}

/// A stored proposal that doesn't read: damaged, or written by a newer gitgud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnreadableProposal {
    pub id: String,
    pub reason: String,
}

/// Every stored proposal, newest first, with the ones that don't read apart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Inbox {
    pub proposals: Vec<ProposalSummary>,
    pub unreadable: Vec<UnreadableProposal>,
}

/// Stable addressable hunk returned by `agent_status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHunk {
    pub id: String,
    pub side: Side,
    pub header: HunkHeader,
    pub preview: String,
    pub added: usize,
    pub removed: usize,
}

/// File entry returned by `agent_status` with stable hunk IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFileStatus {
    pub path: String,
    pub kind: EntryKind,
    pub binary: bool,
    pub hunks: Vec<AgentHunk>,
}

/// Agent-facing repository status snapshot (includes untracked file hunks without `git add -N`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub root: String,
    pub head: Head,
    pub files: Vec<AgentFileStatus>,
    pub risk_flags: Vec<RiskFlag>,
}

/// Input parameters for creating a hidden-ref proposal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CreateProposalInput {
    pub message: String,
    pub why: Option<String>,
    pub agent: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub hunk_ids: Vec<String>,
}

pub(crate) struct TempIndexGuard(PathBuf);

impl TempIndexGuard {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Drop for TempIndexGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let lock = PathBuf::from(format!("{}.lock", self.0.display()));
        let _ = fs::remove_file(lock);
    }
}

pub(crate) struct ReservedProposal(Option<PathBuf>);

impl ReservedProposal {
    pub(crate) fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for ReservedProposal {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

struct ProposalLock(PathBuf);

impl ProposalLock {
    fn acquire(repo: &Repo, proposal_id: &str) -> Result<Self, Error> {
        let dir = proposals_dir(repo);
        fs::create_dir_all(&dir).map_err(read_err)?;
        let lock_path = dir.join(format!(".{proposal_id}.lock"));
        let start = Instant::now();
        loop {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(_) => return Ok(Self(lock_path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Ok(meta) = fs::metadata(&lock_path)
                        && let Ok(modified) = meta.modified()
                        && modified.elapsed().unwrap_or_default() > Duration::from_secs(120)
                    {
                        let _ = fs::remove_file(&lock_path);
                        continue;
                    }
                    if start.elapsed() >= Duration::from_secs(5) {
                        return Err(Error::Refused(format!(
                            "Proposal '{proposal_id}' is busy; try again"
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(read_err(e)),
            }
        }
    }
}

impl Drop for ProposalLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn hash_hunk_id(prefix: Option<&[u8]>, path: &str, hunk: &Hunk, occurrence: usize) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    if let Some(tag) = prefix {
        feed(tag);
        feed(b"\0");
    }
    feed(path.as_bytes());
    feed(b"\0");
    for line in &hunk.lines {
        let stripped = line.text.trim_end_matches(['\r', '\n']);
        match line.kind {
            LineKind::Added => {
                feed(b"+");
                feed(stripped.as_bytes());
                feed(b"\n");
            }
            LineKind::Removed => {
                feed(b"-");
                feed(stripped.as_bytes());
                feed(b"\n");
            }
            LineKind::Context => {}
        }
    }
    if occurrence > 0 {
        feed(b"\0");
        feed(&(occurrence as u64).to_le_bytes());
    }
    format!("{hash:012x}").chars().take(12).collect()
}

/// Deterministic 12-hex-char hunk identifier derived from `path`, changed lines (line-shift
/// invariant), and zero-based duplicate-content `occurrence` index within the same file.
#[must_use]
pub fn stable_hunk_id_at(path: &str, hunk: &Hunk, occurrence: usize) -> String {
    hash_hunk_id(None, path, hunk, occurrence)
}

/// Deterministic 12-hex-char hunk identifier derived from `path` and changed lines.
#[must_use]
pub fn stable_hunk_id(path: &str, hunk: &Hunk) -> String {
    stable_hunk_id_at(path, hunk, 0)
}

fn side_tag(side: Side) -> &'static [u8] {
    match side {
        Side::Staged => b"staged",
        Side::Unstaged => b"unstaged",
    }
}

fn assign_hunk_ids<'a>(
    path: &str,
    side: Side,
    hunks: impl IntoIterator<Item = &'a Hunk>,
) -> Vec<String> {
    let tag = Some(side_tag(side));
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut ids = Vec::new();
    for hunk in hunks {
        let base = hash_hunk_id(tag, path, hunk, 0);
        let occ = seen.entry(base.clone()).or_insert(0);
        let id = if *occ == 0 {
            base
        } else {
            hash_hunk_id(tag, path, hunk, *occ)
        };
        *occ += 1;
        ids.push(id);
    }
    ids
}

fn has_proposal_side(entry: &crate::repo::Entry, side: Side) -> bool {
    match side {
        Side::Staged => entry.index.is_some(),
        Side::Unstaged => entry.worktree.is_some() || entry.kind == EntryKind::Untracked,
    }
}

/// Inspects working copy & staged changes with stable hunk IDs and automatic Unity/LFS risk flags.
///
/// # Errors
/// [`Error::Read`] or git status error.
pub fn agent_status(repo: &Repo, git: &GitCli) -> Result<AgentStatus, Error> {
    let status = repo.status()?;
    let mut files = Vec::new();
    for entry in &status.entries {
        let mut hunks = Vec::new();
        let mut binary = false;
        for side in [Side::Staged, Side::Unstaged] {
            if !has_proposal_side(entry, side) || entry.kind == EntryKind::Conflicted {
                continue;
            }
            if let Ok(diff) = repo.worktree_file_diff(&entry.path, side) {
                binary |= diff.binary;
                let ids = assign_hunk_ids(&entry.path, side, &diff.hunks);
                for (h, hid) in diff.hunks.iter().zip(ids) {
                    hunks.push(to_agent_hunk(side, h, hid));
                }
            }
        }
        files.push(AgentFileStatus {
            path: entry.path.clone(),
            kind: entry.kind,
            binary,
            hunks,
        });
    }
    let risk_flags = compute_risk_flags(repo, git, &status, None);
    Ok(AgentStatus {
        root: status.root.to_string_lossy().into_owned(),
        head: status.head,
        files,
        risk_flags,
    })
}

pub(crate) struct PreparedTree {
    pub(crate) tree_oid: String,
    base_id: String,
    head_oid: Option<ObjectId>,
    pub(crate) head_tree_id: Option<ObjectId>,
    selected_paths: Vec<String>,
}

struct MatchedSidePatches<'a> {
    entry: &'a crate::repo::Entry,
    staged: Vec<Vec<u8>>,
    unstaged: Vec<Vec<u8>>,
}

fn staged_entry_state(
    git: &GitCli,
    root: &Path,
    idx_env: &[(&str, &Path)],
    gix_repo: &gix::Repository,
    path: &str,
) -> Result<Option<(String, String, Vec<u8>)>, Error> {
    let out = if idx_env.is_empty() {
        git.run(
            root,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                path,
            ],
            None,
        )?
    } else {
        git.run_env(
            root,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                path,
            ],
            None,
            idx_env,
        )?
    };
    let Some(rec) = out.split('\0').find(|r| !r.is_empty()) else {
        return Ok(None);
    };
    let Some((meta, _)) = rec.split_once('\t') else {
        return Err(Error::Read(format!("unexpected ls-files record: {rec:?}")));
    };
    let mut parts = meta.split_whitespace();
    let (Some(mode), Some(oid_hex)) = (parts.next(), parts.next()) else {
        return Err(Error::Read(format!("unexpected ls-files meta: {meta:?}")));
    };
    let oid = ObjectId::from_hex(oid_hex.as_bytes()).map_err(read_err)?;
    let mut blob = gix_repo.find_blob(oid).map_err(read_err)?;
    Ok(Some((
        mode.to_owned(),
        oid_hex.to_owned(),
        blob.take_data(),
    )))
}

fn merge_three_way_bytes(
    git: &GitCli,
    repo: &Repo,
    ours: &[u8],
    base: &[u8],
    theirs: &[u8],
    conflict_msg: &str,
) -> Result<Vec<u8>, Error> {
    if is_binary(ours) || is_binary(base) || is_binary(theirs) {
        return Err(Error::Refused(conflict_msg.to_owned()));
    }
    let scratch = Scratch::new(repo, "proposal-merge")?;
    let o = scratch.write("ours", ours)?;
    let b = scratch.write("base", base)?;
    let t = scratch.write("theirs", theirs)?;
    let (code, out, err) = git.run_status_bytes(
        repo.root(),
        &["merge-file", "-p", "--quiet", &o, &b, &t],
        None,
    )?;
    if code == 0 {
        Ok(out)
    } else if code > 0 && code <= 127 {
        Err(Error::Refused(conflict_msg.to_owned()))
    } else {
        Err(crate::cli::command_error(
            &["merge-file", "-p", "--quiet"],
            err.trim().to_owned(),
        ))
    }
}

fn apply_unstaged_on_partial_index(
    repo: &Repo,
    git: &GitCli,
    gix_repo: &gix::Repository,
    tmp_idx: &Path,
    path: &str,
    unstaged_patches: &[u8],
) -> Result<(), Error> {
    let root = repo.root();
    let tmp_env = [("GIT_INDEX_FILE", tmp_idx)];
    let real_state = staged_entry_state(git, root, &[], gix_repo, path)?;
    let scratch = Scratch::new(repo, "proposal-hunk")?;
    let sub_idx = scratch.path("sub.index");
    let sub_env = [("GIT_INDEX_FILE", sub_idx.as_path())];

    if let Some((mode, oid, _)) = &real_state {
        let cacheinfo = format!("{mode},{oid},{path}");
        git.run_env(
            root,
            &["update-index", "--add", "--cacheinfo", &cacheinfo],
            None,
            &sub_env,
        )?;
    } else {
        git.run_env(root, &["read-tree", "--empty"], None, &sub_env)?;
    }
    git.run_env(
        root,
        &["apply", "--cached", "--whitespace=nowarn", "-"],
        Some(unstaged_patches),
        &sub_env,
    )?;

    let unstaged_state = staged_entry_state(git, root, &sub_env, gix_repo, path)?;
    let tmp_state = staged_entry_state(git, root, &tmp_env, gix_repo, path)?;

    let tmp_bytes = tmp_state.as_ref().map(|(_, _, b)| b.as_slice());
    let real_bytes = real_state.as_ref().map(|(_, _, b)| b.as_slice());
    let final_result: Option<(String, Vec<u8>)> = if tmp_bytes == real_bytes {
        unstaged_state.map(|(m, _, b)| (m, b))
    } else {
        let conflict_msg =
            format!("Selected unstaged hunk conflicts with unselected staged changes in {path}");
        match (
            tmp_state.as_ref(),
            real_state.as_ref(),
            unstaged_state.as_ref(),
        ) {
            (Some((_, _, tb)), Some((_, _, rb)), Some((um, _, ub))) => {
                let merged = merge_three_way_bytes(git, repo, tb, rb, ub, &conflict_msg)?;
                Some((um.clone(), merged))
            }
            (None, Some((_, _, rb)), Some((um, _, ub))) => {
                let merged = merge_three_way_bytes(git, repo, &[], rb, ub, &conflict_msg)?;
                if merged.is_empty() {
                    None
                } else {
                    Some((um.clone(), merged))
                }
            }
            (Some(_), Some(_), None) => return Err(Error::Refused(conflict_msg)),
            _ => {
                return Err(Error::Refused(format!(
                    "Cannot isolate unstaged hunk in {path} independently of staged changes"
                )));
            }
        }
    };

    match final_result {
        Some((mode, bytes)) => {
            let new_oid = git
                .run(root, &["hash-object", "-w", "--stdin"], Some(&bytes))?
                .trim()
                .to_owned();
            let cacheinfo = format!("{mode},{new_oid},{path}");
            git.run_env(
                root,
                &["update-index", "--add", "--cacheinfo", &cacheinfo],
                None,
                &tmp_env,
            )?;
        }
        None => {
            git.run_env(
                root,
                &[
                    "--literal-pathspecs",
                    "update-index",
                    "--force-remove",
                    "--",
                    path,
                ],
                None,
                &tmp_env,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn build_proposal_tree(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    input: &CreateProposalInput,
    tmp_idx: &Path,
) -> Result<PreparedTree, Error> {
    let _ = fs::remove_file(tmp_idx);
    let root = repo.root();
    let gix_repo = repo.gix();
    let head_oid = gix_repo.head_id().ok().map(gix::Id::detach);
    let base_id = head_oid
        .map(|oid| oid.to_string())
        .unwrap_or_else(|| "unborn".into());
    let head_tree_id = head_oid
        .and_then(|oid| gix_repo.find_commit(oid).ok())
        .and_then(|c| c.tree_id().ok())
        .map(gix::Id::detach);

    let idx_env = [("GIT_INDEX_FILE", tmp_idx)];
    if let Some(oid) = head_oid {
        let hex = oid.to_string();
        git.run_env(root, &["read-tree", &hex], None, &idx_env)?;
    }

    let selected_paths: Vec<String>;
    if !input.hunk_ids.is_empty() {
        let wanted: HashSet<&str> = input.hunk_ids.iter().map(String::as_str).collect();
        let mut by_file: BTreeMap<String, MatchedSidePatches<'_>> = BTreeMap::new();
        let mut matched_ids = HashSet::new();
        for entry in &status.entries {
            if !input.paths.is_empty() && !input.paths.iter().any(|p| p == &entry.path) {
                continue;
            }
            for side in [Side::Staged, Side::Unstaged] {
                if !has_proposal_side(entry, side) || entry.kind == EntryKind::Conflicted {
                    continue;
                }
                if let Ok(hunks) = repo.side_hunks_with_patches(&entry.path, side) {
                    let ids = assign_hunk_ids(&entry.path, side, hunks.iter().map(|(h, _)| h));
                    for ((_, raw_patch), hid) in hunks.into_iter().zip(ids) {
                        if wanted.contains(hid.as_str()) {
                            let bucket = by_file.entry(entry.path.clone()).or_insert_with(|| {
                                MatchedSidePatches {
                                    entry,
                                    staged: Vec::new(),
                                    unstaged: Vec::new(),
                                }
                            });
                            match side {
                                Side::Staged => bucket.staged.push(raw_patch),
                                Side::Unstaged => bucket.unstaged.push(raw_patch),
                            }
                            matched_ids.insert(hid);
                        }
                    }
                }
            }
        }
        let mut seen_missing = HashSet::new();
        let missing: Vec<&str> = input
            .hunk_ids
            .iter()
            .map(String::as_str)
            .filter(|id| !matched_ids.contains(*id) && seen_missing.insert(*id))
            .collect();
        if !missing.is_empty() {
            return Err(Error::Refused(format!(
                "Unknown or stale hunk ID(s): {}. Refresh status before proposing.",
                missing.join(", ")
            )));
        }
        if by_file.is_empty() {
            return Err(Error::Refused(
                "None of the requested hunk IDs matched current changes".into(),
            ));
        }

        let mut direct_bundle = Vec::new();
        let mut deferred_partial: Vec<(&str, Vec<u8>)> = Vec::new();
        for (path, patches) in &by_file {
            for p in &patches.staged {
                direct_bundle.extend_from_slice(p);
            }
            if !patches.unstaged.is_empty() {
                if patches.entry.index.is_none() {
                    for p in &patches.unstaged {
                        direct_bundle.extend_from_slice(p);
                    }
                } else {
                    let mut combined = Vec::new();
                    for p in &patches.unstaged {
                        combined.extend_from_slice(p);
                    }
                    deferred_partial.push((path.as_str(), combined));
                }
            }
        }

        if !direct_bundle.is_empty() {
            git.run_env(
                root,
                &["apply", "--cached", "--whitespace=nowarn", "-"],
                Some(&direct_bundle),
                &idx_env,
            )?;
        }
        for (path, unstaged_bundle) in deferred_partial {
            apply_unstaged_on_partial_index(repo, git, &gix_repo, tmp_idx, path, &unstaged_bundle)?;
        }
        selected_paths = by_file.into_keys().collect();
    } else {
        let raw_paths: Vec<String> = if input.paths.is_empty() {
            status.entries.iter().map(|e| e.path.clone()).collect()
        } else {
            for p in &input.paths {
                work_tree_path(root, p)?;
            }
            input.paths.clone()
        };
        if raw_paths.is_empty() {
            return Err(Error::Refused(
                "Working copy has no changes to propose".into(),
            ));
        }
        let is_unity = find_unity_root(root).is_some();
        let (expanded, _) = if is_unity {
            expand_meta_pairs(status, &raw_paths)
        } else {
            (raw_paths, Vec::new())
        };
        selected_paths = expanded;
        let pathspec = nul_pathspec(&selected_paths);
        git.run_env(
            root,
            &[
                "--literal-pathspecs",
                "add",
                "-A",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&pathspec),
            &idx_env,
        )?;
    }

    let tree_oid = git
        .run_env(root, &["write-tree"], None, &idx_env)?
        .trim()
        .to_owned();
    Ok(PreparedTree {
        tree_oid,
        base_id,
        head_oid,
        head_tree_id,
        selected_paths,
    })
}

pub(crate) fn commit_prepared_proposal(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    id: &str,
    now: i64,
    input: &CreateProposalInput,
    prepared: PreparedTree,
) -> Result<ProposalSummary, Error> {
    let message = input.message.trim();
    let root = repo.root();
    let mut commit_args = vec!["commit-tree", prepared.tree_oid.as_str()];
    if prepared.head_oid.is_some() {
        commit_args.extend(["-p", prepared.base_id.as_str()]);
    }
    let commit_oid = git
        .run(root, &commit_args, Some(message.as_bytes()))?
        .trim()
        .to_owned();

    let ref_name = format!("{PROPOSAL_REF_PREFIX}{id}");
    git.run(root, &["update-ref", &ref_name, &commit_oid], None)?;

    let filter: BTreeSet<String> = prepared.selected_paths.iter().cloned().collect();
    let risk_flags = compute_risk_flags(repo, git, status, Some(&filter));

    let summary = ProposalSummary {
        id: id.to_owned(),
        short_commit: commit_oid.chars().take(7).collect(),
        commit_id: commit_oid,
        base_id: prepared.base_id,
        message: message.to_owned(),
        why: input.why.as_deref().map(str::trim).unwrap_or("").to_owned(),
        agent: input
            .agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("agent")
            .to_owned(),
        status: ProposalStatus::Pending,
        created_at: now,
        updated_at: now,
        files: prepared.selected_paths,
        risk_flags,
        comments: Vec::new(),
        head_moved: false,
    };
    save_summary(repo, &summary)?;
    Ok(summary)
}

/// Creates a commit under `refs/gitgud/proposals/<id>` using an isolated temporary index so the
/// user's real `.git/index`, working copy, and branches remain completely untouched.
///
/// # Errors
/// [`Error::Refused`] for empty message or empty changeset, or [`Error::Command`] on git failure.
pub fn create_proposal(
    repo: &Repo,
    git: &GitCli,
    input: &CreateProposalInput,
) -> Result<ProposalSummary, Error> {
    let message = input.message.trim();
    if message.is_empty() {
        return Err(Error::Refused(
            "Proposal commit message cannot be empty".into(),
        ));
    }

    let status = repo.status()?;
    create_proposal_with_status(repo, git, &status, input)
}

pub(crate) fn create_proposal_with_status(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    input: &CreateProposalInput,
) -> Result<ProposalSummary, Error> {
    let message = input.message.trim();
    if message.is_empty() {
        return Err(Error::Refused(
            "Proposal commit message cannot be empty".into(),
        ));
    }

    let now = now_secs();
    let prop_dir = proposals_dir(repo);
    fs::create_dir_all(&prop_dir).map_err(read_err)?;
    let (id, reservation) = reserve_proposal_id(repo, now)?;

    let tmp_idx = prop_dir.join(format!("tmp-{id}.index"));
    let _guard = TempIndexGuard(tmp_idx.clone());
    let prepared = build_proposal_tree(repo, git, status, input, &tmp_idx)?;
    if let (Some(head_tid), Ok(tid)) = (
        prepared.head_tree_id,
        ObjectId::from_hex(prepared.tree_oid.as_bytes()),
    ) && head_tid == tid
    {
        return Err(Error::Refused(
            "Proposal has no changes compared to HEAD".into(),
        ));
    }

    let summary = commit_prepared_proposal(repo, git, status, &id, now, input, prepared)?;
    reservation.disarm();
    Ok(summary)
}

/// The readable proposals in `.git/gitgud/proposals/`, newest first.
///
/// # Errors
/// [`Error::Read`] if the folder can't be listed.
pub fn list_proposals(repo: &Repo) -> Result<Vec<ProposalSummary>, Error> {
    Ok(inbox(repo)?.proposals)
}

/// Every proposal in `.git/gitgud/proposals/`.
///
/// # Errors
/// [`Error::Read`] if the folder can't be listed.
pub fn inbox(repo: &Repo) -> Result<Inbox, Error> {
    let dir = proposals_dir(repo);
    if !dir.is_dir() {
        return Ok(Inbox::default());
    }
    let cur_head = repo
        .gix()
        .head_id()
        .ok()
        .map(|id| id.to_string())
        .unwrap_or_else(|| "unborn".into());
    let mut out = Vec::new();
    let mut unreadable = Vec::new();
    for entry in fs::read_dir(&dir).map_err(read_err)? {
        let entry = entry.map_err(read_err)?;
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(id) = p.file_stem().and_then(|s| s.to_str()).filter(|s| is_id(s)) else {
            continue;
        };
        let read = match fs::read_to_string(&p) {
            // Empty: its id is reserved, an agent is still writing it.
            Ok(body) if body.trim().is_empty() => continue,
            Ok(body) => serde_json::from_str::<ProposalSummary>(&body).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => Err(e.to_string()),
        };
        let mut item = match read {
            Ok(item) => item,
            Err(reason) => {
                unreadable.push(UnreadableProposal {
                    id: id.to_owned(),
                    reason,
                });
                continue;
            }
        };
        item.head_moved = matches!(
            item.status,
            ProposalStatus::Pending | ProposalStatus::ChangesRequested
        ) && cur_head != item.base_id;
        out.push(item);
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    unreadable.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(Inbox {
        proposals: out,
        unreadable,
    })
}

/// Deletes a proposal that doesn't read, with its hidden commit's ref.
///
/// # Errors
/// [`Error::Refused`] for one that reads (reject it) or an unknown id; git's error.
pub fn remove_unreadable(repo: &Repo, git: &GitCli, proposal_id: &str) -> Result<(), Error> {
    ensure_id(proposal_id)?;
    let _lock = ProposalLock::acquire(repo, proposal_id)?;
    if !inbox(repo)?.unreadable.iter().any(|u| u.id == proposal_id) {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' isn't unreadable: reject it instead"
        )));
    }
    let ref_name = format!("{PROPOSAL_REF_PREFIX}{proposal_id}");
    git.run(repo.root(), &["update-ref", "-d", &ref_name], None)?;
    fs::remove_file(summary_path(repo, proposal_id)).map_err(read_err)
}

/// Ids come from agents and become file names: only what `reserve_proposal_id` makes.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn ensure_id(id: &str) -> Result<(), Error> {
    if is_id(id) {
        return Ok(());
    }
    Err(Error::Refused(format!("'{id}' is not a proposal id")))
}

/// Result returned by [`wait_for_proposal`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitProposalResult {
    pub proposal: ProposalSummary,
    pub timed_out: bool,
}

/// Polls until proposal `id` leaves [`ProposalStatus::Pending`] or `timeout_secs` elapses.
///
/// # Errors
/// [`Error::Refused`] if the proposal doesn't exist, or [`Error::Read`] if metadata fails to read.
pub fn wait_for_proposal(
    repo: &Repo,
    id: &str,
    timeout_secs: u64,
    poll_interval: Duration,
) -> Result<WaitProposalResult, Error> {
    let never = AtomicBool::new(false);
    wait_for_proposal_cancel(repo, id, timeout_secs, poll_interval, &never)
}

/// Polls until proposal `id` leaves [`ProposalStatus::Pending`], `timeout_secs` elapses, or `cancel` is set.
///
/// # Errors
/// [`Error::Cancelled`] if cancelled, [`Error::Refused`] if the proposal doesn't exist, or [`Error::Read`].
pub fn wait_for_proposal_cancel(
    repo: &Repo,
    id: &str,
    timeout_secs: u64,
    poll_interval: Duration,
    cancel: &AtomicBool,
) -> Result<WaitProposalResult, Error> {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let interval = poll_interval.max(Duration::from_millis(20));
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let proposal = get_proposal(repo, id)?;
        if proposal.status != ProposalStatus::Pending {
            return Ok(WaitProposalResult {
                proposal,
                timed_out: false,
            });
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(WaitProposalResult {
                proposal,
                timed_out: true,
            });
        }
        let mut remaining = interval.min(deadline - now);
        while !remaining.is_zero() {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let slice = remaining.min(Duration::from_millis(50));
            std::thread::sleep(slice);
            remaining = remaining.saturating_sub(slice);
        }
    }
}

/// Fetches a single proposal by ID.
///
/// # Errors
/// [`Error::Refused`] if not found.
pub fn get_proposal(repo: &Repo, proposal_id: &str) -> Result<ProposalSummary, Error> {
    ensure_id(proposal_id)?;
    let path = summary_path(repo, proposal_id);
    if !path.is_file() {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' not found"
        )));
    }
    let body = fs::read_to_string(&path).map_err(read_err)?;
    let mut item: ProposalSummary = serde_json::from_str(&body).map_err(read_err)?;
    let cur_head = repo
        .gix()
        .head_id()
        .ok()
        .map(|id| id.to_string())
        .unwrap_or_else(|| "unborn".into());
    item.head_moved = matches!(
        item.status,
        ProposalStatus::Pending | ProposalStatus::ChangesRequested
    ) && cur_head != item.base_id;
    Ok(item)
}

/// Reads the diff for `path` inside a stored proposal commit.
///
/// # Errors
/// [`Error::Read`] / [`Error::Refused`].
pub fn proposal_file_diff(repo: &Repo, proposal_id: &str, path: &str) -> Result<FileDiff, Error> {
    let prop = get_proposal(repo, proposal_id)?;
    repo.commit_file_diff(&prop.commit_id, path)
}

/// Appends review feedback to a proposal and sets status to `ChangesRequested`.
///
/// # Errors
/// [`Error::Refused`] if empty comment or finalized proposal.
pub fn request_changes(
    repo: &Repo,
    proposal_id: &str,
    comment: &str,
    path: Option<&str>,
) -> Result<ProposalSummary, Error> {
    let text = comment.trim();
    if text.is_empty() {
        return Err(Error::Refused("Feedback comment cannot be empty".into()));
    }
    let _lock = ProposalLock::acquire(repo, proposal_id)?;
    let mut prop = get_proposal(repo, proposal_id)?;
    if !matches!(
        prop.status,
        ProposalStatus::Pending | ProposalStatus::ChangesRequested
    ) {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' is already finalized"
        )));
    }
    let now = now_secs();
    prop.comments.push(ProposalComment {
        id: format!("c-{now}-{}", prop.comments.len() + 1),
        author: reviewer(repo),
        text: text.to_owned(),
        path: path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        time: now,
    });
    prop.status = ProposalStatus::ChangesRequested;
    prop.updated_at = now;
    save_summary(repo, &prop)?;
    Ok(prop)
}

/// Rejects an active proposal and deletes its hidden ref.
///
/// # Errors
/// [`Error::Refused`] / [`Error::Command`].
pub fn reject_proposal(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    reason: Option<&str>,
) -> Result<ProposalSummary, Error> {
    finalize_close(repo, git, proposal_id, ProposalStatus::Rejected, reason)
}

/// Agent withdraws its active proposal and deletes its hidden ref.
///
/// # Errors
/// [`Error::Refused`] / [`Error::Command`].
pub fn withdraw_proposal(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
) -> Result<ProposalSummary, Error> {
    finalize_close(repo, git, proposal_id, ProposalStatus::Withdrawn, None)
}

enum WorktreeSync {
    Keep,
    CheckoutIndex,
    RemoveFile,
    WriteMerged(Vec<u8>),
}

fn reset_index_to_head(root: &Path, git: &GitCli, has_head: bool) -> Result<(), Error> {
    if has_head {
        git.run(root, &["reset", "-q", "HEAD"], None).map(drop)
    } else {
        git.run(root, &["read-tree", "--empty"], None).map(drop)
    }
}

fn blob_in_tree(
    repo: &gix::Repository,
    tree: Option<&gix::Tree<'_>>,
    path: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let Some(tree) = tree else {
        return Ok(None);
    };
    let Some(entry) = tree.lookup_entry_by_path(path).map_err(read_err)? else {
        return Ok(None);
    };
    let mode = entry.mode();
    if mode.is_blob_or_symlink() {
        let mut blob = repo.find_blob(entry.object_id()).map_err(read_err)?;
        return Ok(Some(blob.take_data()));
    }
    if mode.is_commit() {
        return Ok(Some(
            format!("Subproject commit {}\n", entry.object_id()).into_bytes(),
        ));
    }
    Ok(None)
}

fn write_worktree_filtered(
    root: &Path,
    gix_repo: &gix::Repository,
    path: &str,
    git_bytes: &[u8],
) -> Result<(), Error> {
    use gix::filter::plumbing::driver::apply::Delay;
    use gix::filter::plumbing::pipeline::convert::to_worktree::Options;

    let (mut pipeline, _index) = gix_repo.filter_pipeline(None).map_err(read_err)?;
    let options = Options {
        can_delay: Delay::Forbid,
        ..Options::default()
    };
    let mut converted = pipeline
        .convert_to_worktree(git_bytes, BStr::new(path), options)
        .map_err(read_err)?;
    let mut out = Vec::new();
    converted.read_to_end(&mut out).map_err(read_err)?;
    let dest = root.join(path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(read_err)?;
    }
    fs::write(dest, out).map_err(read_err)
}

/// Approves a proposal: replays its selected files/patch onto current HEAD using `--3way` if
/// HEAD moved, preserves non-conflicting unstaged changes, commits via real `git commit` (so
/// hooks/signing run), updates proposal status, and cleans up the hidden ref.
///
/// # Errors
/// [`Error::Refused`] or [`Error::Command`] on conflict/empty message/invalid path.
pub fn approve_proposal(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    message_override: Option<&str>,
    selected_paths: &[String],
) -> Result<ProposalSummary, Error> {
    let _lock = ProposalLock::acquire(repo, proposal_id)?;
    let mut prop = get_proposal(repo, proposal_id)?;
    if !matches!(
        prop.status,
        ProposalStatus::Pending | ProposalStatus::ChangesRequested
    ) {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' is not pending review"
        )));
    }
    let final_msg = message_override
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(&prop.message)
        .to_owned();

    let allowed: HashSet<&str> = prop.files.iter().map(String::as_str).collect();
    let paths: Vec<String> = if selected_paths.is_empty() {
        prop.files.clone()
    } else {
        let mut seen = HashSet::new();
        let mut filtered = Vec::with_capacity(selected_paths.len());
        for p in selected_paths {
            if !allowed.contains(p.as_str()) {
                return Err(Error::Refused(format!(
                    "Path '{p}' is not part of proposal '{proposal_id}'"
                )));
            }
            if seen.insert(p.clone()) {
                filtered.push(p.clone());
            }
        }
        filtered
    };
    if paths.is_empty() {
        return Err(Error::Refused("Select at least one file to approve".into()));
    }

    let root = repo.root();
    for p in &paths {
        work_tree_path(root, p)?;
    }

    let gix_repo = repo.gix();
    let has_head = gix_repo.head_id().is_ok();
    // The commit below takes the whole index, so anything already staged would go in too.
    if has_head {
        match git.run_status(root, &["diff", "--cached", "--quiet"], None)? {
            (0, ..) => {}
            (1, ..) => {
                return Err(Error::Refused(
                    "Unstage your staged changes first: approving commits everything staged".into(),
                ));
            }
            (_, stdout, stderr) => {
                return Err(crate::cli::command_error(
                    &["diff", "--cached", "--quiet"],
                    crate::cli::failure_message(&stdout, &stderr),
                ));
            }
        }
    } else if !repo.cached_index()?.entries().is_empty() {
        return Err(Error::Refused(
            "Unstage your staged changes first: approving commits everything staged".into(),
        ));
    }

    let patch_bytes = diff_bytes_for_proposal(repo, git, &prop, &paths)?;
    if patch_bytes.is_empty() {
        return Err(Error::Refused(
            "Selected proposal files already match current HEAD".into(),
        ));
    }

    let head_tree = if has_head {
        Some(gix_repo.head_tree().map_err(read_err)?)
    } else {
        None
    };
    let mut old_head_blobs: Vec<Option<Vec<u8>>> = Vec::with_capacity(paths.len());
    for path in &paths {
        old_head_blobs.push(blob_in_tree(&gix_repo, head_tree.as_ref(), path)?);
    }

    // Apply onto the real index via 3-way merge so moved-HEAD changes replay cleanly.
    let (code, stdout, stderr) = git.run_status(
        root,
        &["apply", "--cached", "--3way", "-"],
        Some(&patch_bytes),
    )?;
    if code != 0 {
        reset_index_to_head(root, git, has_head)?;
        return Err(Error::Refused(format!(
            "Cannot replay proposal onto current HEAD without conflicts:\n{}",
            crate::cli::failure_message(&stdout, &stderr)
        )));
    }

    let fresh_gix = gix::open(root).map_err(read_err)?;
    let applied = fresh_gix.index_or_empty().map_err(read_err)?;
    let (mut pipeline, wt_index) = fresh_gix.filter_pipeline(None).map_err(read_err)?;
    let mut sync_plan: Vec<(&str, WorktreeSync)> = Vec::with_capacity(paths.len());
    for (path, old_head) in paths.iter().zip(old_head_blobs.iter()) {
        let new_index = match applied.entry_by_path(path.as_str().into()) {
            Some(e) => Some(fresh_gix.find_blob(e.id).map_err(read_err)?.take_data()),
            None => None,
        };
        let worktree = repo.worktree_as_git_with(&mut pipeline, &wt_index, path)?;
        let action = if worktree == new_index {
            WorktreeSync::Keep
        } else if worktree == *old_head {
            if new_index.is_some() {
                WorktreeSync::CheckoutIndex
            } else {
                WorktreeSync::RemoveFile
            }
        } else if let (Some(base), Some(new_b), Some(wt)) = (old_head, &new_index, &worktree)
            && !is_binary(base)
            && !is_binary(new_b)
            && !is_binary(wt)
        {
            let conflict_msg = format!(
                "Working copy has conflicting uncommitted changes in {path}; commit, stash, or discard them before approving"
            );
            match merge_three_way_bytes(git, repo, new_b, base, wt, &conflict_msg) {
                Ok(merged) if merged == *wt => WorktreeSync::Keep,
                Ok(merged) => WorktreeSync::WriteMerged(merged),
                Err(e) => {
                    let _ = reset_index_to_head(root, git, has_head);
                    return Err(e);
                }
            }
        } else {
            let _ = reset_index_to_head(root, git, has_head);
            return Err(Error::Refused(format!(
                "Working copy has uncommitted changes in {path}; commit, stash, or discard them before approving"
            )));
        };
        sync_plan.push((path.as_str(), action));
    }

    if let Err(e) = git.run(root, &["commit", "-m", &final_msg], None) {
        let _ = reset_index_to_head(root, git, has_head);
        return Err(e);
    }

    let mut checkout = Vec::new();
    for (path, action) in sync_plan {
        match action {
            WorktreeSync::Keep => {}
            WorktreeSync::CheckoutIndex => {
                checkout.extend_from_slice(path.as_bytes());
                checkout.push(0);
            }
            WorktreeSync::RemoveFile => {
                remove_worktree_path(&root.join(path)).map_err(read_err)?;
            }
            WorktreeSync::WriteMerged(bytes) => {
                write_worktree_filtered(root, &fresh_gix, path, &bytes)?;
            }
        }
    }
    if !checkout.is_empty() {
        git.run(
            root,
            &["checkout-index", "-f", "-z", "--stdin"],
            Some(&checkout),
        )?;
    }

    prop.status = ProposalStatus::Approved;
    prop.message = final_msg;
    prop.updated_at = now_secs();
    prop.head_moved = false;
    save_summary(repo, &prop)?;

    let ref_name = format!("{PROPOSAL_REF_PREFIX}{proposal_id}");
    git.run(root, &["update-ref", "-d", &ref_name], None)?;
    Ok(prop)
}

/// Active proposals whose hidden commit refs resolve (for Graph dashed ghost row rendering).
pub(crate) fn active_proposal_refs(
    repo: &Repo,
) -> Result<Vec<(String, ObjectId, ObjectId)>, Error> {
    let gix_repo = repo.gix();
    let platform = gix_repo.references().map_err(read_err)?;
    let mut items: Vec<(i64, String, ObjectId, ObjectId)> = Vec::new();
    for reference in platform.prefixed(PROPOSAL_REF_PREFIX).map_err(read_err)? {
        let reference = reference.map_err(|e| Error::Read(e.to_string()))?;
        let full = reference.name().as_bstr().to_string();
        let Some(id) = full.strip_prefix(PROPOSAL_REF_PREFIX) else {
            continue;
        };
        if !is_id(id) {
            continue;
        }
        let path = summary_path(repo, id);
        let Ok(body) = fs::read_to_string(&path) else {
            continue;
        };
        if body.trim().is_empty() {
            continue;
        }
        let Ok(item) = serde_json::from_str::<ProposalSummary>(&body) else {
            continue;
        };
        if !matches!(
            item.status,
            ProposalStatus::Pending | ProposalStatus::ChangesRequested
        ) {
            continue;
        }
        let Ok(commit_oid) = ObjectId::from_hex(item.commit_id.as_bytes()) else {
            continue;
        };
        if gix_repo.find_commit(commit_oid).is_err() {
            continue;
        }
        let base_oid = ObjectId::from_hex(item.base_id.as_bytes())
            .unwrap_or_else(|_| ObjectId::null(gix_repo.object_hash()));
        items.push((item.created_at, item.id, commit_oid, base_oid));
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(items
        .into_iter()
        .map(|(_, id, commit_oid, base_oid)| (id, commit_oid, base_oid))
        .collect())
}

fn finalize_close(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    status: ProposalStatus,
    reason: Option<&str>,
) -> Result<ProposalSummary, Error> {
    let _lock = ProposalLock::acquire(repo, proposal_id)?;
    let mut prop = get_proposal(repo, proposal_id)?;
    if !matches!(
        prop.status,
        ProposalStatus::Pending | ProposalStatus::ChangesRequested
    ) {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' is already finalized"
        )));
    }
    let now = now_secs();
    if let Some(note) = reason.map(str::trim).filter(|s| !s.is_empty()) {
        prop.comments.push(ProposalComment {
            id: format!("c-{now}-{}", prop.comments.len() + 1),
            author: reviewer(repo),
            text: note.to_owned(),
            path: None,
            time: now,
        });
    }
    let ref_name = format!("{PROPOSAL_REF_PREFIX}{proposal_id}");
    git.run(repo.root(), &["update-ref", "-d", &ref_name], None)?;
    prop.status = status;
    prop.updated_at = now;
    prop.head_moved = false;
    save_summary(repo, &prop)?;
    Ok(prop)
}

/// The reviewer's name for comments: git's `user.name`.
fn reviewer(repo: &Repo) -> String {
    repo.gix()
        .config_snapshot()
        .string("user.name")
        .map_or_else(|| "You".to_owned(), |name| name.to_string())
}

fn diff_bytes_for_proposal(
    repo: &Repo,
    git: &GitCli,
    prop: &ProposalSummary,
    paths: &[String],
) -> Result<Vec<u8>, Error> {
    // Literal, so `a[1].txt` never also picks `a1.txt`.
    let mut args = vec!["--literal-pathspecs", "diff", "--binary"];
    if prop.base_id == "unborn" {
        args = vec![
            "--literal-pathspecs",
            "diff-tree",
            "-p",
            "--binary",
            "--root",
            &prop.commit_id,
            "--",
        ];
    } else {
        args.push(&prop.base_id);
        args.push(&prop.commit_id);
        args.push("--");
    }
    for p in paths {
        args.push(p.as_str());
    }
    git.run_bytes(repo.root(), &args, None)
}

fn compute_risk_flags(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    only_paths: Option<&BTreeSet<String>>,
) -> Vec<RiskFlag> {
    let mut flags = Vec::new();
    let in_scope = |p: &str| only_paths.is_none_or(|set| set.contains(p));

    for issue in check_meta_issues(repo, status) {
        if !in_scope(&issue.path) {
            continue;
        }
        let kind = match issue.kind {
            MetaIssueKind::MissingMeta => "missingMeta",
            MetaIssueKind::OrphanMeta => "orphanMeta",
            MetaIssueKind::GuidCollision => "guidCollision",
            MetaIssueKind::CaseMismatch => "caseMismatch",
        };
        flags.push(RiskFlag {
            kind: kind.into(),
            path: issue.path,
            detail: issue.detail,
        });
    }

    let scoped_paths: Vec<String> = status
        .entries
        .iter()
        .filter(|e| in_scope(&e.path))
        .map(|e| e.path.clone())
        .collect();
    let lfs_set = repo.lfs_paths(&scoped_paths).unwrap_or_default();
    let lfs_info = if lfs_set.is_empty() {
        None
    } else {
        lfs::lfs_info(git, repo).ok()
    };
    // Asking the server is a network round trip: only when a changed file is in
    // LFS. When it can't answer, no file is called unlocked.
    let held_locks: Option<HashSet<String>> = lfs_info
        .as_ref()
        .filter(|info| info.supports_locks && !lfs_set.is_empty())
        .and_then(|_| lfs::lfs_locks_list(git, repo).ok())
        .map(|list| list.into_iter().map(|l| l.path).collect());

    for entry in &status.entries {
        if !in_scope(&entry.path) {
            continue;
        }
        let full = repo.root().join(&entry.path);
        // The head tells binary from text and a pointer from content: textures can
        // be hundreds of MB.
        let disk_bytes = read_head(&full);
        if entry.worktree == Some(crate::repo::Change::Deleted)
            || entry.index == Some(crate::repo::Change::Deleted)
        {
            flags.push(RiskFlag {
                kind: "deletedFile".into(),
                path: entry.path.clone(),
                detail: format!("Deletes existing file {}", entry.path),
            });
        } else if let Some((bytes, len)) = &disk_bytes
            && is_binary(bytes)
        {
            flags.push(RiskFlag {
                kind: "binaryFile".into(),
                path: entry.path.clone(),
                detail: format!("Binary file changed ({len} bytes)"),
            });
        }
        if lfs_set.contains(&entry.path) {
            if let Some((bytes, _)) = &disk_bytes
                && lfs::is_lfs_pointer(bytes)
            {
                flags.push(RiskFlag {
                    kind: "lfsPointer".into(),
                    path: entry.path.clone(),
                    detail: format!("Worktree file {} is an unhydrated LFS pointer", entry.path),
                });
            }
            if held_locks
                .as_ref()
                .is_some_and(|held| !held.contains(&entry.path))
            {
                flags.push(RiskFlag {
                    kind: "unlockedLfs".into(),
                    path: entry.path.clone(),
                    detail: format!("LFS-tracked asset {} is not locked", entry.path),
                });
            }
        }
    }

    flags
}

/// The first 8 KiB of `path` and its full size, `None` when it can't be read.
fn read_head(path: &Path) -> Option<(Vec<u8>, u64)> {
    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = Vec::with_capacity(8192);
    file.take(8192).read_to_end(&mut head).ok()?;
    Some((head, len))
}

fn to_agent_hunk(side: Side, hunk: &Hunk, id: String) -> AgentHunk {
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut preview = String::new();
    for line in &hunk.lines {
        match line.kind {
            LineKind::Added => {
                added += 1;
                if preview.is_empty() {
                    preview = format!("+{}", line.text.trim_end());
                }
            }
            LineKind::Removed => {
                removed += 1;
                if preview.is_empty() {
                    preview = format!("-{}", line.text.trim_end());
                }
            }
            LineKind::Context => {}
        }
    }
    AgentHunk {
        id,
        side,
        header: HunkHeader::from(hunk),
        preview: preview.chars().take(80).collect(),
        added,
        removed,
    }
}

fn nul_pathspec(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in paths {
        out.extend_from_slice(p.as_bytes());
        out.push(0);
    }
    out
}

pub(crate) fn proposals_dir(repo: &Repo) -> PathBuf {
    repo.gix().common_dir().join("gitgud").join("proposals")
}

fn summary_path(repo: &Repo, id: &str) -> PathBuf {
    proposals_dir(repo).join(format!("{id}.json"))
}

fn save_summary(repo: &Repo, summary: &ProposalSummary) -> Result<(), Error> {
    let json = serde_json::to_vec_pretty(summary).map_err(read_err)?;
    crate::atomic_file::write_atomic(&summary_path(repo, &summary.id), &json, true)
        .map_err(read_err)
}

pub(crate) fn reserve_proposal_id(
    repo: &Repo,
    now: i64,
) -> Result<(String, ReservedProposal), Error> {
    let pid = std::process::id();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    loop {
        let seq = PROPOSAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("p-{now}-{:04x}-{pid:x}-{seq:x}", millis & 0xffff);
        let path = summary_path(repo, &id);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                drop(file);
                return Ok((id, ReservedProposal(Some(path))));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(read_err(e)),
        }
    }
}
