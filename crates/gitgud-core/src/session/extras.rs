use std::thread::{ScopedJoinHandle, scope};

use serde::Serialize;

use super::Session;
use crate::branches::Branches;
use crate::change_stats::ChangeStats;
use crate::lfs::LfsInfo;
use crate::proposals::Inbox;
use crate::repo::Error;
use crate::stacks::BranchStack;
use crate::stash::StashEntry;
use crate::tags::TagInfo;
use crate::unity::UnityInfo;
use crate::worktrees::WorktreeInfo;

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoRefsExtras {
    pub unity: Option<UnityInfo>,
    pub unity_error: Option<String>,
    pub branches: Option<Branches>,
    pub branch_error: Option<String>,
    pub stashes: Option<Vec<StashEntry>>,
    pub stash_error: Option<String>,
    pub lfs: Option<LfsInfo>,
    pub lfs_error: Option<String>,
    pub tags: Option<Vec<TagInfo>>,
    pub tags_error: Option<String>,
    pub stacks: Option<Vec<BranchStack>>,
    pub stacks_error: Option<String>,
    pub worktrees: Option<Vec<WorktreeInfo>>,
    pub worktrees_error: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatusExtras {
    pub change_stats: Option<ChangeStats>,
    pub change_stats_error: Option<String>,
    pub proposals: Option<Inbox>,
    pub proposals_error: Option<String>,
}

type Split<T> = (Option<T>, Option<String>);

fn split<T>(r: Result<T, Error>) -> Split<T> {
    match r {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e.to_string())),
    }
}

fn join<T>(handle: ScopedJoinHandle<'_, Split<T>>) -> Split<T> {
    handle
        .join()
        .unwrap_or_else(|_| (None, Some("background read panicked".into())))
}

impl Session {
    /// What the sidebar shows of repo `id`'s refs, read side by side; a part that fails
    /// says why and leaves the others.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn refs_extras(&self, id: u32) -> Result<RepoRefsExtras, Error> {
        let open = self.get(id)?;
        Ok(scope(|s| {
            let unity = s.spawn(|| split(self.unity_info(id)));
            let branches = s.spawn(|| split(open.repo.branches()));
            let stashes = s.spawn(|| split(open.repo.stashes()));
            let lfs = s.spawn(|| split(self.lfs_info(id)));
            let tags = s.spawn(|| split(self.tags(id)));
            let stacks = s.spawn(|| split(self.branch_stacks(id)));
            let (worktrees, worktrees_error) = split(self.worktrees_list(id));
            let (unity, unity_error) = join(unity);
            let (branches, branch_error) = join(branches);
            let (stashes, stash_error) = join(stashes);
            let (lfs, lfs_error) = join(lfs);
            let (tags, tags_error) = join(tags);
            let (stacks, stacks_error) = join(stacks);
            RepoRefsExtras {
                unity,
                unity_error,
                branches,
                branch_error,
                stashes,
                stash_error,
                lfs,
                lfs_error,
                tags,
                tags_error,
                stacks,
                stacks_error,
                worktrees,
                worktrees_error,
            }
        }))
    }

    /// Repo `id`'s proposals and, with `include_stats`, the changed lines of its status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn status_extras(&self, id: u32, include_stats: bool) -> Result<RepoStatusExtras, Error> {
        self.get(id)?;
        let ((change_stats, change_stats_error), (proposals, proposals_error)) = if include_stats {
            scope(|s| {
                let proposals = s.spawn(|| split(self.proposals_list(id)));
                let stats = split(self.change_stats(id));
                (stats, join(proposals))
            })
        } else {
            ((None, None), split(self.proposals_list(id)))
        };
        Ok(RepoStatusExtras {
            change_stats,
            change_stats_error,
            proposals,
            proposals_error,
        })
    }
}
