use std::collections::HashSet;
use std::path::Path;

use super::tree::merge_three_way_bytes;
use super::{
    PROPOSAL_REF_PREFIX, ProposalStatus, ProposalSummary, get_proposal, lock_proposal, save_summary,
};
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::diff::is_binary;
use crate::paths::{remove_worktree_path, work_tree_path};
use crate::repo::{Error, Repo, read_err};
use crate::worktree::{index_bytes, write_from_git};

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

/// What follows once a proposal's files are staged.
#[derive(Clone, Copy)]
enum Then<'a> {
    Leave,
    Commit {
        message: Option<&'a str>,
        undo_commits: bool,
    },
}

/// Approves a proposal: replays its selected files/patch onto current HEAD using `--3way` if
/// HEAD moved, preserves non-conflicting unstaged changes, commits via real `git commit` (so
/// hooks/signing run), updates proposal status, and cleans up the hidden ref. A failure can
/// leave its files on disk: run it through the op log, which takes them back.
///
/// # Errors
/// [`Error::Refused`] or [`Error::Command`] on conflict/empty message/invalid path;
/// [`Error::UndoesCommits`] when it would, without `undo_commits`.
pub fn approve_proposal(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    message_override: Option<&str>,
    selected_paths: &[String],
    undo_commits: bool,
) -> Result<ProposalSummary, Error> {
    let then = Then::Commit {
        message: message_override,
        undo_commits,
    };
    approve(repo, git, proposal_id, selected_paths, then)
}

/// As [`approve_proposal`], but only stages the files, beside anything staged already. A failure
/// can leave some of them staged: run it through the op log, which takes them back.
///
/// # Errors
/// [`Error::Refused`] or [`Error::Command`] on conflict/invalid path, or while a merge, rebase...
/// is in progress.
pub fn stage_proposal(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    selected_paths: &[String],
) -> Result<ProposalSummary, Error> {
    repo.ensure_idle()?;
    approve(repo, git, proposal_id, selected_paths, Then::Leave)
}

fn approve(
    repo: &Repo,
    git: &GitCli,
    proposal_id: &str,
    selected_paths: &[String],
    then: Then,
) -> Result<ProposalSummary, Error> {
    let _lock = lock_proposal(repo, proposal_id)?;
    let mut prop = get_proposal(repo, proposal_id)?;
    if !prop.status.is_open() {
        return Err(Error::Refused(format!(
            "Proposal '{proposal_id}' is not pending review"
        )));
    }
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

    let has_head = repo.gix().head_id().is_ok();
    if let Then::Commit { .. } = then {
        ensure_nothing_staged(repo, git, has_head)?;
    }

    let patch_bytes = diff_bytes_for_proposal(repo, git, &prop, &paths)?;
    if patch_bytes.is_empty() {
        return Err(Error::Refused(
            "Selected proposal files already match current HEAD".into(),
        ));
    }

    let was_staged = staged_blobs(&gix::open(root).map_err(read_err)?, &paths)?;
    let unstage = || match then {
        Then::Leave => Ok(()),
        Then::Commit { .. } => reset_index_to_head(root, git, has_head),
    };

    // Apply onto the real index via 3-way merge so moved-HEAD changes replay cleanly.
    let (code, stdout, stderr) = git.run_status(
        root,
        &["apply", "--cached", "--3way", "-"],
        Some(&patch_bytes),
    )?;
    if code != 0 {
        unstage()?;
        return Err(Error::Refused(format!(
            "Cannot replay proposal onto current HEAD without conflicts:\n{}",
            crate::cli::failure_message(&stdout, &stderr)
        )));
    }

    let finish = || -> Result<_, Error> {
        if let Then::Commit {
            undo_commits: false,
            ..
        } = then
        {
            let undone = repo.commits_undone(git, false)?;
            if !undone.is_empty() {
                return Err(Error::UndoesCommits(undone));
            }
        }
        let applied = gix::open(root).map_err(read_err)?;
        let plan = plan_sync(repo, git, &applied, &paths, &was_staged)?;
        // Before the commit: its hooks read the files on disk.
        sync_worktree(root, git, &applied, plan)?;
        let mut message = prop.message.as_str();
        if let Then::Commit { message: typed, .. } = then {
            message = typed
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or(message);
            git.run(root, &["commit", "-F", "-"], Some(message.as_bytes()))?;
        }
        Ok(message.to_owned())
    };
    let message = finish().inspect_err(|_| {
        if let Err(e) = unstage() {
            eprintln!("gitgud: the proposal is still staged, its index can't be reset: {e}");
        }
    })?;

    prop.status = ProposalStatus::Approved;
    prop.staged = matches!(then, Then::Leave);
    prop.message = message;
    prop.updated_at = now_secs();
    prop.head_moved = false;
    save_summary(repo, &prop)?;

    let ref_name = format!("{PROPOSAL_REF_PREFIX}{proposal_id}");
    git.run(root, &["update-ref", "-d", &ref_name], None)?;
    Ok(prop)
}

/// Refuses when something is staged: the commit takes the whole index, so it would go in too.
fn ensure_nothing_staged(repo: &Repo, git: &GitCli, has_head: bool) -> Result<(), Error> {
    let staged = if has_head {
        let args = ["diff", "--cached", "--quiet"];
        match git.run_status(repo.root(), &args, None)? {
            (0, ..) => false,
            (1, ..) => true,
            (_, stdout, stderr) => {
                return Err(crate::cli::command_error(
                    &args,
                    crate::cli::failure_message(&stdout, &stderr),
                ));
            }
        }
    } else {
        !repo.cached_index()?.entries().is_empty()
    };
    if staged {
        return Err(Error::Refused(
            "Unstage your staged changes first: approving commits everything staged".into(),
        ));
    }
    Ok(())
}

/// What the index of `gix` has of each of `paths`.
fn staged_blobs(gix: &gix::Repository, paths: &[String]) -> Result<Vec<Option<Vec<u8>>>, Error> {
    let index = gix.index_or_empty().map_err(read_err)?;
    paths
        .iter()
        .map(|path| match index.entry_by_path(path.as_str().into()) {
            Some(e) => index_bytes(gix, e),
            None => Ok(None),
        })
        .collect()
}

/// How each of `paths` reaches the version just staged in `applied`'s index, from the one that
/// `was_staged`, keeping unstaged edits; [`Error::Refused`] when they conflict with it.
fn plan_sync<'a>(
    repo: &Repo,
    git: &GitCli,
    applied: &gix::Repository,
    paths: &'a [String],
    was_staged: &[Option<Vec<u8>>],
) -> Result<Vec<(&'a str, WorktreeSync)>, Error> {
    let now_staged = staged_blobs(applied, paths)?;
    let (mut pipeline, wt_index) = applied.filter_pipeline(None).map_err(read_err)?;
    let mut plan = Vec::with_capacity(paths.len());
    for ((path, old), new_index) in paths.iter().zip(was_staged).zip(now_staged) {
        let worktree = repo.worktree_as_git_with(&mut pipeline, &wt_index, path)?;
        let action = if worktree == new_index {
            WorktreeSync::Keep
        } else if worktree == *old {
            if new_index.is_some() {
                WorktreeSync::CheckoutIndex
            } else {
                WorktreeSync::RemoveFile
            }
        } else if let (Some(base), Some(new_b), Some(wt)) = (old, &new_index, &worktree)
            && !is_binary(base)
            && !is_binary(new_b)
            && !is_binary(wt)
        {
            let conflict_msg = format!(
                "Working copy has conflicting uncommitted changes in {path}; commit, stash, or discard them before approving"
            );
            let merged = merge_three_way_bytes(git, repo, new_b, base, wt, &conflict_msg)?;
            if merged == *wt {
                WorktreeSync::Keep
            } else {
                WorktreeSync::WriteMerged(merged)
            }
        } else {
            return Err(Error::Refused(format!(
                "Working copy has uncommitted changes in {path}; commit, stash, or discard them before approving"
            )));
        };
        plan.push((path.as_str(), action));
    }
    Ok(plan)
}

fn sync_worktree(
    root: &Path,
    git: &GitCli,
    applied: &gix::Repository,
    plan: Vec<(&str, WorktreeSync)>,
) -> Result<(), Error> {
    let mut checkout = Vec::new();
    for (path, action) in plan {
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
                write_from_git(applied, root, path, &bytes)?;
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
    Ok(())
}

/// Bytes of paths one command line carries, well under Windows' 32k limit.
const PATHS_PER_COMMAND: usize = 24_000;

fn diff_bytes_for_proposal(
    repo: &Repo,
    git: &GitCli,
    prop: &ProposalSummary,
    paths: &[String],
) -> Result<Vec<u8>, Error> {
    let from = match prop.base_id.as_str() {
        "unborn" => "--root",
        base => base,
    };
    // Literal, so `a[1].txt` never also picks `a1.txt`. `diff-tree`, not `diff`: the user's
    // diff settings would change the patch.
    let base = [
        "--literal-pathspecs",
        "diff-tree",
        "-p",
        "--binary",
        from,
        &prop.commit_id,
        "--",
    ];
    if paths.len() == prop.files.len() {
        return git.run_bytes(repo.root(), &base, None);
    }
    let mut patch = Vec::new();
    let mut args = base.to_vec();
    let mut bytes = 0;
    for path in paths {
        if bytes > 0 && bytes + path.len() > PATHS_PER_COMMAND {
            patch.extend(git.run_bytes(repo.root(), &args, None)?);
            args.truncate(base.len());
            bytes = 0;
        }
        args.push(path);
        bytes += path.len() + 1;
    }
    patch.extend(git.run_bytes(repo.root(), &args, None)?);
    Ok(patch)
}
