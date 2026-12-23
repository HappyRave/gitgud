use gix::ObjectId;
use gix::remote::Direction;
use serde::{Deserialize, Serialize};

use crate::branches::{ahead_behind, count_only_in, reject_option_like};
use crate::cli::GitCli;
use crate::remote_url::pr_url_for;
use crate::repo::{Error, Repo, read_err};
use crate::task::{Cancel, Progress};

const MAX_PUSH_COMMITS: usize = 50;

/// Strategy for pulling changes from an upstream branch (spec §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PullStrategy {
    /// Follow `pull.rebase` / `pull.ff`, defaulting to fast-forward only.
    Auto,
    FfOnly,
    Merge,
    Rebase,
}

/// Outcome of a pull operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PullOutcome {
    UpToDate,
    FastForwarded,
    Merged,
    Rebased,
    Conflicts,
    Diverged {
        ahead: u32,
        behind: u32,
        upstream: String,
    },
}

/// Summary of what pulling the current branch would use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullTarget {
    pub branch: String,
    pub remote: Option<String>,
    pub upstream_full: String,
    pub upstream_short: String,
}

/// One commit waiting to be pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PushCommit {
    pub short_id: String,
    pub subject: String,
}

/// Summary shown by the Push dialog before sending commits to a remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PushInfo {
    pub branch: String,
    pub remote: Option<String>,
    pub remote_branch: String,
    pub upstream: Option<String>,
    /// The commit `upstream` was at for these counts: what a force-push may overwrite.
    pub upstream_id: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub needs_force: bool,
    pub commits: Vec<PushCommit>,
    pub remotes: Vec<String>,
    pub pr_url: Option<String>,
}

/// Which branch a push sends, and where to.
#[derive(Debug, Clone, Copy, Default)]
pub struct PushSpec<'a> {
    pub remote: &'a str,
    pub branch: &'a str,
    /// Its name on the remote; empty for the same one.
    pub remote_branch: &'a str,
    pub set_upstream: bool,
    /// Overwrites the remote branch only while it is at this commit id; when empty, only
    /// while the remote has no such branch.
    pub lease: Option<&'a str>,
}

impl Repo {
    /// Returns the current branch's tracking target for a pull, or refuses if
    /// HEAD is detached / unborn or has no upstream configured.
    pub fn pull_target(&self) -> Result<PullTarget, Error> {
        let repo = self.gix();
        let head = repo.head().map_err(read_err)?;
        let (branch_ref, branch) = match head.detach_repo() {
            gix::HeadOwned::Symbolic(r) => {
                let short = r.name.shorten().to_string();
                (r.name, short)
            }
            gix::HeadOwned::Unborn(name) => {
                let short = name.shorten().to_string();
                (name, short)
            }
            gix::HeadOwned::Detached { .. } => {
                return Err(Error::Refused(
                    "HEAD is detached: check out a branch before pulling".into(),
                ));
            }
        };
        let remote = repo
            .branch_remote_name(branch_ref.shorten(), Direction::Fetch)
            .map(|n| n.as_bstr().to_string());
        let upstream = repo
            .branch_remote_tracking_ref_name(branch_ref.as_ref(), Direction::Fetch)
            .transpose()
            .map_err(read_err)?
            .ok_or_else(|| {
                Error::Refused(format!(
                    "branch {branch} has no upstream branch to pull from"
                ))
            })?;
        Ok(PullTarget {
            branch,
            remote,
            upstream_short: upstream.shorten().to_string(),
            upstream_full: upstream.as_bstr().to_string(),
        })
    }

    /// Resolves git's configured `branch.<name>.rebase` / `pull.rebase` / `pull.ff` strategy,
    /// defaulting to [`PullStrategy::FfOnly`] when unconfigured (spec §3.2).
    pub fn configured_pull_strategy_with(
        &self,
        reload_config: bool,
    ) -> Result<PullStrategy, Error> {
        let gix_repo = if reload_config {
            gix::open(self.root()).map_err(read_err)?
        } else {
            self.gix()
        };
        let cfg = gix_repo.config_snapshot();
        let branch_rebase = match gix_repo.head_name().map_err(read_err)? {
            Some(head) => cfg
                .string(&format!("branch.{}.rebase", head.shorten()))
                .map(|s| s.to_string().trim().to_ascii_lowercase()),
            None => None,
        };
        let rebase = branch_rebase.or_else(|| {
            cfg.string("pull.rebase")
                .map(|s| s.to_string().trim().to_ascii_lowercase())
        });
        let ff = cfg
            .string("pull.ff")
            .map(|s| s.to_string().trim().to_ascii_lowercase());
        Ok(match rebase.as_deref() {
            Some("true" | "merges" | "interactive" | "yes" | "on" | "1") => PullStrategy::Rebase,
            Some("false" | "no" | "off" | "0") => {
                if ff.as_deref() == Some("only") {
                    PullStrategy::FfOnly
                } else {
                    PullStrategy::Merge
                }
            }
            _ => match ff.as_deref() {
                Some("true" | "false" | "yes" | "no" | "on" | "off" | "1" | "0") => {
                    PullStrategy::Merge
                }
                _ => PullStrategy::FfOnly,
            },
        })
    }

    /// Saves `pull.rebase` in the repository's local config when the user asks
    /// gitgud to remember their Merge / Rebase choice.
    pub fn set_pull_rebase(&self, git: &GitCli, rebase: bool) -> Result<(), Error> {
        git.run(
            self.root(),
            &[
                "config",
                "--local",
                "pull.rebase",
                if rebase { "true" } else { "false" },
            ],
            None,
        )?;
        if !rebase {
            git.run(self.root(), &["config", "--local", "pull.ff", "true"], None)?;
        }
        Ok(())
    }

    /// Computes ahead / behind of `HEAD` relative to `upstream_full` (`None`
    /// when the upstream tracking ref doesn't exist locally yet).
    pub fn upstream_counts(&self, upstream_full: &str) -> Result<(u32, u32), Error> {
        let repo = self.gix();
        let mut up_ref = repo
            .try_find_reference(upstream_full)
            .map_err(read_err)?
            .ok_or_else(|| {
                Error::Refused(format!(
                    "upstream ref {upstream_full} was not found on the remote"
                ))
            })?;
        let up_id = up_ref.peel_to_id().map_err(read_err)?.detach();
        let head = repo.head().map_err(read_err)?;
        if head.is_unborn() {
            Ok((0, 1))
        } else {
            let tip = repo.head_id().map_err(read_err)?.detach();
            ahead_behind(&repo, tip, up_id)
        }
    }

    /// Fast-forwards the current branch to `upstream`.
    pub fn fast_forward(
        &self,
        git: &GitCli,
        upstream: &str,
        on_progress: &mut dyn FnMut(crate::task::Progress),
    ) -> Result<(), Error> {
        let upstream = reject_option_like(upstream, "upstream")?;
        // Not cancellable: it is a write, and the op log records it.
        git.run_with_progress(
            self.root(),
            &[
                "merge",
                "--ff-only",
                "--no-stat",
                "--no-autostash",
                "--progress",
                "--end-of-options",
                upstream,
            ],
            on_progress,
            &crate::task::Cancel::default(),
        )
        .map(drop)
    }

    /// Summary of what pushing the current branch (to `remote_override` or its
    /// configured remote) will send.
    ///
    /// # Errors
    /// [`Error::Refused`] when HEAD is detached or unborn; [`Error::Read`] on
    /// git read errors.
    pub fn push_info(&self, remote_override: Option<&str>) -> Result<PushInfo, Error> {
        let repo = self.gix();
        let head = repo.head().map_err(read_err)?;
        let (branch_ref, branch, tip) = match head.detach_repo() {
            gix::HeadOwned::Symbolic(r) => {
                let short = r.name.shorten().to_string();
                let id = repo
                    .head_id()
                    .map_err(|_| Error::Refused("make a commit before pushing".into()))?
                    .detach();
                (r.name, short, id)
            }
            gix::HeadOwned::Unborn(_) => {
                return Err(Error::Refused("make a commit before pushing".into()));
            }
            gix::HeadOwned::Detached { .. } => {
                return Err(Error::Refused(
                    "HEAD is detached: create or switch to a branch before pushing".into(),
                ));
            }
        };

        let mut remotes: Vec<String> = repo
            .remote_names()
            .into_iter()
            .map(|n| n.to_string())
            .collect();
        remotes.sort();
        if let Some(pos) = remotes.iter().position(|r| r == "origin") {
            let origin = remotes.remove(pos);
            remotes.insert(0, origin);
        }

        let configured_remote = repo
            .branch_remote_name(branch_ref.shorten(), Direction::Push)
            .or_else(|| repo.branch_remote_name(branch_ref.shorten(), Direction::Fetch))
            .map(|n| n.as_bstr().to_string());

        let remote = remote_override
            .map(ToOwned::to_owned)
            .or_else(|| configured_remote.clone())
            .or_else(|| remotes.first().cloned());

        let matches_configured = remote_override.is_none()
            || (configured_remote.is_some() && remote == configured_remote);
        let configured_merge = repo
            .config_snapshot()
            .string(&format!("branch.{branch}.merge"))
            .map(|s| {
                let s = s.to_string();
                s.strip_prefix("refs/heads/").unwrap_or(&s).to_owned()
            });
        let remote_branch = if matches_configured {
            configured_merge.unwrap_or_else(|| branch.clone())
        } else {
            branch.clone()
        };

        let upstream_full = if matches_configured {
            match repo
                .branch_remote_tracking_ref_name(branch_ref.as_ref(), Direction::Fetch)
                .transpose()
                .map_err(read_err)?
            {
                Some(r) => Some(r.as_bstr().to_string()),
                None => remote
                    .as_deref()
                    .map(|r| map_remote_tracking_ref(&repo, r, &remote_branch)),
            }
        } else {
            remote
                .as_deref()
                .map(|r| map_remote_tracking_ref(&repo, r, &remote_branch))
        };

        let mut upstream_id = None;
        let (upstream, ahead, behind, commits) = if let Some(full) = &upstream_full
            && let Some(mut u) = repo.try_find_reference(full.as_str()).map_err(read_err)?
        {
            let up_id = u.peel_to_id().map_err(read_err)?.detach();
            upstream_id = Some(up_id.to_string());
            let short_up = Some(u.name().shorten().to_string());
            if tip == up_id {
                (short_up, 0, 0, Vec::new())
            } else {
                let (ahead, commits, saw_up) =
                    count_and_collect(&repo, tip, &[up_id], Some(up_id), MAX_PUSH_COMMITS)?;
                let behind = if saw_up {
                    0
                } else {
                    count_only_in(&repo, up_id, tip)?
                };
                (short_up, ahead, behind, commits)
            }
        } else {
            let mut hidden = Vec::new();
            let refs = repo.references().map_err(read_err)?;
            for r in refs.remote_branches().map_err(read_err)? {
                let mut r = r.map_err(|e| Error::Read(e.to_string()))?;
                if matches!(r.target(), gix::refs::TargetRef::Symbolic(_)) {
                    continue;
                }
                if let Ok(id) = r.peel_to_id() {
                    hidden.push(id.detach());
                }
            }
            let (count, commits, _) =
                count_and_collect(&repo, tip, &hidden, None, MAX_PUSH_COMMITS)?;
            (None, count, 0u32, commits)
        };

        let pr_url = remote
            .as_deref()
            .and_then(|r| self.remote_url(r))
            .and_then(|u| pr_url_for(&u, &remote_branch));

        Ok(PushInfo {
            branch,
            remote,
            remote_branch,
            upstream,
            upstream_id,
            ahead,
            behind,
            needs_force: behind > 0,
            commits,
            remotes,
            pr_url,
        })
    }

    /// Runs `push` with progress and cancel.
    ///
    /// # Errors
    /// [`Error::Cancelled`], [`Error::Refused`] when its remote is empty, or
    /// [`Error::Command`] with git's message.
    pub fn push(
        &self,
        git: &GitCli,
        push: PushSpec<'_>,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = reject_option_like(push.remote, "remote")?;
        let branch = reject_option_like(push.branch, "branch")?;
        let target = if push.remote_branch.trim().is_empty() {
            branch
        } else {
            reject_option_like(push.remote_branch, "remote branch")?
        };
        let refspec = format!("refs/heads/{branch}:refs/heads/{target}");
        let mut args = vec!["push", "--progress"];
        if push.set_upstream {
            args.push("--set-upstream");
        }
        let lease = push
            .lease
            .map(|id| format!("--force-with-lease=refs/heads/{target}:{id}"));
        args.extend(lease.as_deref());
        args.push("--end-of-options");
        args.push(remote);
        args.push(&refspec);
        git.run_push_with_progress(self.root(), &args, on_progress, cancel)
            .map(drop)
    }

    /// Deletes `branch` on `remote`. Irreversible remotely.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn delete_remote_branch(
        &self,
        git: &GitCli,
        remote: &str,
        branch: &str,
    ) -> Result<(), Error> {
        self.delete_remote_branch_with_progress(
            git,
            remote,
            branch,
            &mut |_| {},
            &Cancel::default(),
        )
    }

    /// Deletes `branch` on `remote` with progress and cancellation.
    ///
    /// # Errors
    /// [`Error::Cancelled`], [`Error::Refused`], or [`Error::Command`].
    pub fn delete_remote_branch_with_progress(
        &self,
        git: &GitCli,
        remote: &str,
        branch: &str,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = reject_option_like(remote, "remote")?;
        let branch = reject_option_like(branch, "branch")?;
        let refspec = format!("refs/heads/{branch}");
        git.run_with_progress(
            self.root(),
            &[
                "push",
                "--progress",
                "--delete",
                "--end-of-options",
                remote,
                &refspec,
            ],
            on_progress,
            cancel,
        )
        .map(drop)
    }
}

fn map_remote_tracking_ref(
    repo: &gix::Repository,
    remote_name: &str,
    remote_branch: &str,
) -> String {
    let fallback = || format!("refs/remotes/{remote_name}/{remote_branch}");
    let Ok(remote) = repo.find_remote(remote_name) else {
        return fallback();
    };
    let full_src = format!("refs/heads/{remote_branch}");
    let specs: Vec<_> = remote
        .refspecs(Direction::Fetch)
        .iter()
        .map(gix::refspec::RefSpec::to_ref)
        .filter(|s| s.source().is_some() && s.destination().is_some())
        .collect();
    if specs.is_empty() {
        return fallback();
    }
    let group = gix::refspec::MatchGroup { specs };
    let out = group.match_lhs(
        Some(gix::refspec::match_group::Item {
            full_ref_name: full_src.as_str().into(),
            target: None,
            object: None,
        })
        .into_iter(),
    );
    out.mappings
        .into_iter()
        .find_map(|m| m.rhs.map(|rhs| rhs.to_string()))
        .unwrap_or_else(fallback)
}

fn count_and_collect(
    repo: &gix::Repository,
    tip: ObjectId,
    hidden: &[ObjectId],
    watch_parent: Option<ObjectId>,
    limit: usize,
) -> Result<(u32, Vec<PushCommit>, bool), Error> {
    let mut commits = Vec::new();
    let mut count = 0u32;
    let mut saw_watch = false;
    for info in crate::repo::rev_walk_excluding(repo, tip, hidden.iter().copied())? {
        let info = info?;
        count += 1;
        if let Some(target) = watch_parent
            && info.parent_ids().any(|p| p == target)
        {
            saw_watch = true;
        }
        if commits.len() < limit {
            let commit = repo.find_commit(info.id).map_err(read_err)?;
            let msg = commit.message().map_err(read_err)?;
            commits.push(PushCommit {
                short_id: info.id.to_hex_with_len(7).to_string(),
                subject: msg.summary().to_string(),
            });
        }
    }
    Ok((count, commits, saw_watch))
}
