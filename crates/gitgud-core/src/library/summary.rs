use std::path::Path;

use gix::remote::Direction;

use super::{RepoSummary, display_path, is_unity_project};
use crate::branches::ahead_behind;
use crate::clock::{now_secs, unix_secs};
use crate::remote_url::HostKind;
use crate::repo::{self, Repo, Status};

/// Computes a repository summary using only local files and `gix` (never network).
#[must_use]
pub fn inspect_repo_summary(path: &Path, prev_locks: Option<(usize, Option<i64>)>) -> RepoSummary {
    let Ok(repo) = repo::open(path) else {
        let (locks_held, locks_checked_at) = prev_locks.unwrap_or((0, None));
        return RepoSummary {
            path: display_path(path),
            missing: true,
            branch: None,
            detached: false,
            dirty_count: 0,
            untracked_count: 0,
            ahead: 0,
            behind: 0,
            fetched_at: None,
            locks_held,
            locks_checked_at,
            last_activity: None,
            host: HostKind::None,
            is_unity: is_unity_project(path),
            checked_at: now_secs(),
        };
    };
    summary_of(path, &repo, repo.status().ok().as_ref(), prev_locks)
}

pub(super) fn summary_of(
    path: &Path,
    repo: &Repo,
    status: Option<&Status>,
    prev_locks: Option<(usize, Option<i64>)>,
) -> RepoSummary {
    let (locks_held, locks_checked_at) = prev_locks.unwrap_or((0, None));
    let (branch, detached) = match status.map(|s| &s.head) {
        Some(repo::Head::Branch { name } | repo::Head::Unborn { name }) => {
            (Some(name.clone()), false)
        }
        Some(repo::Head::Detached { id }) => (Some(id.clone()), true),
        None => (None, false),
    };
    let entries = status.map_or(&[][..], |s| &s.entries[..]);
    let dirty_count = entries.len();
    let untracked_count = entries
        .iter()
        .filter(|e| e.kind == repo::EntryKind::Untracked)
        .count();

    let gix_repo = repo.gix();
    let (ahead, behind) = head_ahead_behind(&gix_repo).unwrap_or_default();
    let fetched_at = std::fs::metadata(gix_repo.common_dir().join("FETCH_HEAD"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(unix_secs);
    let last_activity = gix_repo
        .head_commit()
        .ok()
        .and_then(|c| c.committer().ok().map(|sig| sig.seconds()));
    let host = repo.primary_host();
    let is_unity = is_unity_project(repo.root());

    RepoSummary {
        path: display_path(path),
        missing: false,
        branch,
        detached,
        dirty_count,
        untracked_count,
        ahead,
        behind,
        fetched_at,
        locks_held,
        locks_checked_at,
        last_activity,
        host,
        is_unity,
        checked_at: now_secs(),
    }
}

/// Ahead / behind of the branch HEAD is on; `None` without one, or without an upstream here.
fn head_ahead_behind(repo: &gix::Repository) -> Option<(u32, u32)> {
    let mut head = repo.head_ref().ok()??;
    let upstream = repo
        .branch_remote_tracking_ref_name(head.name(), Direction::Fetch)?
        .ok()?;
    let mut up = repo.try_find_reference(upstream.as_ref()).ok()??;
    let tip = head.peel_to_id().ok()?.detach();
    ahead_behind(repo, tip, up.peel_to_id().ok()?.detach()).ok()
}
