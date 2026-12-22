use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use gix::bstr::BStr;

use super::tree::merge_three_way_bytes;
use super::{
    PROPOSAL_REF_PREFIX, ProposalLock, ProposalStatus, ProposalSummary, get_proposal, save_summary,
};
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::diff::is_binary;
use crate::paths::{remove_worktree_path, work_tree_path};
use crate::repo::{Error, Repo, read_err};
use crate::worktree::index_bytes;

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

    let commit = || -> Result<_, Error> {
        let applied = gix::open(root).map_err(read_err)?;
        let plan = plan_sync(repo, git, &applied, &paths, &old_head_blobs)?;
        git.run(root, &["commit", "-m", &final_msg], None)?;
        Ok((applied, plan))
    };
    let (applied, sync_plan) = commit().inspect_err(|_| {
        if let Err(e) = reset_index_to_head(root, git, has_head) {
            eprintln!("gitgud: the proposal is still staged, its index can't be reset: {e}");
        }
    })?;

    prop.status = ProposalStatus::Approved;
    prop.message = final_msg;
    prop.updated_at = now_secs();
    prop.head_moved = false;
    save_summary(repo, &prop)?;

    sync_worktree(root, git, &applied, sync_plan)?;

    let ref_name = format!("{PROPOSAL_REF_PREFIX}{proposal_id}");
    git.run(root, &["update-ref", "-d", &ref_name], None)?;
    Ok(prop)
}

/// How each of `paths` reaches the version just staged in `applied`'s index, keeping unstaged
/// edits; [`Error::Refused`] when they conflict with it.
fn plan_sync<'a>(
    repo: &Repo,
    git: &GitCli,
    applied: &gix::Repository,
    paths: &'a [String],
    old_head_blobs: &[Option<Vec<u8>>],
) -> Result<Vec<(&'a str, WorktreeSync)>, Error> {
    let index = applied.index_or_empty().map_err(read_err)?;
    let (mut pipeline, wt_index) = applied.filter_pipeline(None).map_err(read_err)?;
    let mut plan = Vec::with_capacity(paths.len());
    for (path, old_head) in paths.iter().zip(old_head_blobs) {
        let new_index = match index.entry_by_path(path.as_str().into()) {
            Some(e) => index_bytes(applied, e)?,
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
                write_worktree_filtered(root, applied, path, &bytes)?;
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
    // Literal, so `a[1].txt` never also picks `a1.txt`.
    let base: &[&str] = if prop.base_id == "unborn" {
        &[
            "--literal-pathspecs",
            "diff-tree",
            "-p",
            "--binary",
            "--root",
            &prop.commit_id,
            "--",
        ]
    } else {
        &[
            "--literal-pathspecs",
            "diff",
            "--binary",
            &prop.base_id,
            &prop.commit_id,
            "--",
        ]
    };
    if paths.len() == prop.files.len() {
        return git.run_bytes(repo.root(), base, None);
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
