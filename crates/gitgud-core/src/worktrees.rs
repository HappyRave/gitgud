use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::cli::GitCli;
use crate::proposals::{
    CreateProposalInput, ProposalSummary, create_proposal_with_status, get_proposal,
};
use crate::repo::{self, Error, Repo, read_err};

/// A git worktree attached to the repository (including the main working tree).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub dirty_count: usize,
    /// The one `repo` is open on.
    pub is_main: bool,
}

/// Lists all git worktrees attached to `repo` as `git worktree list` does, with their changed
/// file counts; `repo`'s own is `dirty_here`.
///
/// # Errors
/// [`Error::Read`] if the worktrees can't be read.
pub fn list_worktrees(repo: &Repo, dirty_here: usize) -> Result<Vec<WorktreeInfo>, Error> {
    let gix = repo.gix();
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let here = canon(repo.root());
    let mut infos = Vec::new();
    for worktree in gix.worktrees_including_main().map_err(read_err)? {
        let worktree = worktree.map_err(read_err)?;
        let path = worktree.workdir().unwrap_or_else(|| worktree.common_dir());
        let is_main = canon(path) == here;
        let dirty_count = if is_main {
            dirty_here
        } else {
            repo::open(path)
                .and_then(|r| r.status())
                .map_or(0, |s| s.entries.len())
        };
        let head = worktree.head().map_err(read_err)?;
        infos.push(WorktreeInfo {
            path: path.to_string_lossy().replace('\\', "/"),
            branch: head.referent_name().map(|n| n.shorten().to_string()),
            head: head
                .id()
                .map_or_else(|| gix.object_hash().null(), gix::Id::detach)
                .to_string(),
            dirty_count,
            is_main,
        });
    }
    Ok(infos)
}

/// Captures uncommitted changes inside linked `worktree_path` into a shared proposal on `main_repo`.
///
/// # Errors
/// [`Error::Refused`] if the worktree does not belong to `main_repo`, is clean, or message empty;
/// [`Error::Command`] / [`Error::Read`] on git failure.
pub fn propose_from_worktree(
    main_repo: &Repo,
    git: &GitCli,
    worktree_path: &Path,
    message: &str,
    why: Option<&str>,
    agent: Option<&str>,
) -> Result<ProposalSummary, Error> {
    let wt_repo = repo::open(worktree_path)?;
    let main_common = fs::canonicalize(main_repo.gix().common_dir())
        .unwrap_or_else(|_| main_repo.gix().common_dir().to_path_buf());
    let wt_common = fs::canonicalize(wt_repo.gix().common_dir())
        .unwrap_or_else(|_| wt_repo.gix().common_dir().to_path_buf());
    if main_common != wt_common {
        return Err(Error::Refused(
            "Selected folder is not a linked worktree of this repository".into(),
        ));
    }

    let status = wt_repo.status()?;
    if status.entries.is_empty() {
        return Err(Error::Refused(
            "Selected worktree has no uncommitted changes to propose".into(),
        ));
    }
    let input = CreateProposalInput {
        message: message.to_owned(),
        why: why.map(str::to_owned),
        agent: Some(
            agent
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("worktree")
                .to_owned(),
        ),
        paths: Vec::new(),
        hunk_ids: Vec::new(),
    };
    let summary = create_proposal_with_status(&wt_repo, git, &status, &input)?;
    get_proposal(main_repo, &summary.id)
}
