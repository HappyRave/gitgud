mod approve;
mod risk;
mod tree;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::diff::{FileDiff, Hunk, LineKind};
use crate::repo::{EntryKind, Error, Head, Repo, Status, read_err};
use crate::worktree::{HunkHeader, Side};
pub use approve::approve_proposal;
use risk::compute_risk_flags;
pub(crate) use tree::{PreparedTree, build_proposal_tree};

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
            match repo.worktree_file_diff(&entry.path, side) {
                Ok(diff) => {
                    binary |= diff.binary;
                    let ids = assign_hunk_ids(&entry.path, side, &diff.hunks);
                    for (h, hid) in diff.hunks.iter().zip(ids) {
                        hunks.push(to_agent_hunk(side, h, hid));
                    }
                }
                Err(e) => eprintln!("gitgud: no hunks listed for {}: {e}", entry.path),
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
