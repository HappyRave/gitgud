use std::path::Path;

use gitgud_core::blame::{BlameLine, FileCommit};
use gitgud_core::branches::Branches;
use gitgud_core::change_stats::{ChangeStats, FileStat};
use gitgud_core::compare::{Comparison, Mode as CompareMode, Point};
use gitgud_core::diff::{CommitDetail, FileDiff};
use gitgud_core::graph::{GraphOrder, Row};
use gitgud_core::lfs::LfsInfo;
use gitgud_core::library::LibraryStore;
use gitgud_core::oplog::{OpEntry, OpLogStats, ReflogEntry};
use gitgud_core::ops::{CommitOptions, ResetMode};
use gitgud_core::proposals::{Inbox, ProposalSummary};
use gitgud_core::repo::Error;
use gitgud_core::repo_state::RepoState;
use gitgud_core::session::{Opened, Reverted, Session};
use gitgud_core::stacks::BranchStack;
use gitgud_core::stash::StashEntry;
use gitgud_core::tags::TagInfo;
use gitgud_core::unity::UnityInfo;
use gitgud_core::worktree::{HunkHeader, LineSelect, Side};
use gitgud_core::worktrees::WorktreeInfo;
use tauri::{AppHandle, Manager, Runtime, State};

#[derive(Debug, serde::Serialize, specta::Type)]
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

#[derive(Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoStatusExtras {
    pub change_stats: Option<ChangeStats>,
    pub change_stats_error: Option<String>,
    pub proposals: Option<Inbox>,
    pub proposals_error: Option<String>,
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorktreeAction {
    Stage { paths: Vec<String> },
    Unstage { paths: Vec<String> },
    Discard { paths: Vec<String> },
    StageHunk { path: String, hunk: HunkHeader },
    UnstageHunk { path: String, hunk: HunkHeader },
    DiscardHunk { path: String, hunk: HunkHeader },
    StageLines { path: String, select: LineSelect },
    UnstageLines { path: String, select: LineSelect },
    DiscardLines { path: String, select: LineSelect },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DiffTarget {
    Commit { commit: String },
    Worktree { side: Side },
    Stash { index: usize },
    Compare { from: Point, to: Point },
    Proposal { proposal_id: String },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StatsTarget {
    Commit { commit: String },
    Stash { index: usize },
    Compare { from: Point, to: Point },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RevertTarget {
    Undo,
    Redo,
    To { entry: u64 },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProposalOp {
    Approve {
        proposal_id: String,
        message: Option<String>,
        selected_paths: Vec<String>,
    },
    Reject {
        proposal_ids: Vec<String>,
        reason: Option<String>,
    },
    Remove {
        proposal_id: String,
    },
}

fn split_result<T>(r: Result<T, Error>) -> (Option<T>, Option<String>) {
    match r {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e.to_string())),
    }
}

fn join_split<T>(
    handle: std::thread::ScopedJoinHandle<'_, (Option<T>, Option<String>)>,
) -> (Option<T>, Option<String>) {
    handle
        .join()
        .unwrap_or_else(|_| (None, Some("background read panicked".into())))
}

#[tauri::command]
pub async fn open_repo<R: Runtime>(app: AppHandle<R>, path: String) -> Result<Opened, Error> {
    crate::blocking(app, move |app| {
        let session = app.state::<Session>();
        let library = app.state::<LibraryStore>();
        let change_app = app.clone();
        let counting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rerun = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let opened = session.open_watched(&path, move |id| {
            rerun.store(true, std::sync::atomic::Ordering::Release);
            if counting.swap(true, std::sync::atomic::Ordering::AcqRel) {
                return;
            }
            let app = change_app.clone();
            let counting = counting.clone();
            let rerun = rerun.clone();
            tauri::async_runtime::spawn_blocking(move || {
                loop {
                    rerun.store(false, std::sync::atomic::Ordering::Release);
                    let changes = match app.state::<Session>().change_count(id) {
                        Ok(count) => Some(count),
                        Err(e) => {
                            eprintln!("gitgud: cannot count the changes of repo {id}: {e}");
                            None
                        }
                    };
                    crate::emit_repo_changed(&app, id, changes);
                    if !rerun.load(std::sync::atomic::Ordering::Acquire) {
                        counting.store(false, std::sync::atomic::Ordering::Release);
                        if !rerun.load(std::sync::atomic::Ordering::Acquire)
                            || counting.swap(true, std::sync::atomic::Ordering::AcqRel)
                        {
                            break;
                        }
                    }
                }
            });
        })?;
        if let Err(e) = library.touch_repo(opened.root.to_string_lossy().as_ref()) {
            eprintln!("gitgud: cannot update library last_opened: {e}");
        }
        if let Err(e) = super::keeper::start(app, opened.id, &opened.root) {
            let _ = session.close(opened.id);
            return Err(e);
        }
        Ok(opened)
    })
    .await
}

#[tauri::command]
pub async fn close_repo<R: Runtime>(app: AppHandle<R>, id: u32) -> Result<(), Error> {
    crate::blocking(app, move |app| app.state::<Session>().close(id)).await
}

#[tauri::command]
pub async fn graph_row_of(
    session: State<'_, Session>,
    id: u32,
    commit: String,
) -> Result<Option<usize>, Error> {
    Ok(session.get(id)?.graph.row_of(&commit))
}

/// Re-sorts every open graph in `order`; open repos get `repo-changed` so their
/// views refresh into it.
#[tauri::command]
pub async fn set_graph_order<R: Runtime>(
    app: AppHandle<R>,
    order: GraphOrder,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        for id in app.state::<Session>().set_graph_order(order) {
            crate::emit_repo_changed(app, id, None);
        }
        Ok(())
    })
    .await
}

session_cmd!(repo_state(id: u32) -> RepoState => |s| s.repo_state(id));
session_cmd!(refresh_repo(id: u32) -> Opened => |s| s.refresh(id));
session_cmd!(refresh_index(id: u32) -> Opened => |s| s.refresh_index(id));
session_cmd!(graph_rows(id: u32, start: usize, count: usize) -> Vec<Row> => |s| s.graph_rows(id, start, count));
session_cmd!(graph_find(id: u32, query: String, in_files: Option<bool>) -> Vec<usize> => |s| {
    if in_files.unwrap_or(false) {
        s.find_in_files(id, &query)
    } else {
        let open = s.get(id)?;
        open.graph.find(&open.repo, &query)
    }
});
session_cmd!(commit_detail(id: u32, commit: String) -> CommitDetail => |s| s.get(id)?.repo.commit_detail(&commit));
session_cmd!(file_diff(id: u32, target: DiffTarget, path: String, ignore_whitespace: Option<bool>) -> FileDiff => |s| {
    let ws = ignore_whitespace.unwrap_or(false);
    match target {
        DiffTarget::Commit { commit } => s.get(id)?.repo.commit_file_diff_with(&commit, &path, ws),
        DiffTarget::Worktree { side } => s.get(id)?.repo.worktree_file_diff_with(&path, side, ws),
        DiffTarget::Stash { index } => s.get(id)?.repo.stash_file_diff_with(index, &path, ws),
        DiffTarget::Compare { from, to } => s.compare_file_diff(id, &from, &to, &path, ws),
        DiffTarget::Proposal { proposal_id } => s.proposal_file_diff(id, &proposal_id, &path),
    }
});
session_cmd!(worktree_mutate(id: u32, action: WorktreeAction) -> Opened => |s| match action {
    WorktreeAction::Stage { paths } => s.stage(id, &paths),
    WorktreeAction::Unstage { paths } => s.unstage(id, &paths),
    WorktreeAction::Discard { paths } => s.discard(id, &paths),
    WorktreeAction::StageHunk { path, hunk } => s.stage_hunk(id, &path, hunk),
    WorktreeAction::UnstageHunk { path, hunk } => s.unstage_hunk(id, &path, hunk),
    WorktreeAction::DiscardHunk { path, hunk } => s.discard_hunk(id, &path, hunk),
    WorktreeAction::StageLines { path, select } => s.stage_lines(id, &path, &select),
    WorktreeAction::UnstageLines { path, select } => s.unstage_lines(id, &path, &select),
    WorktreeAction::DiscardLines { path, select } => s.discard_lines(id, &path, &select),
});
session_cmd!(commit(id: u32, message: String, amend: Option<bool>, signoff: Option<bool>, no_verify: Option<bool>) -> Opened => |s| {
    s.commit_with(id, &message, CommitOptions {
        amend: amend.unwrap_or(false),
        signoff: signoff.unwrap_or(false),
        no_verify: no_verify.unwrap_or(false),
    })
});
session_cmd!(head_commit_message(id: u32) -> Option<String> => |s| s.get(id)?.repo.head_commit_message());
session_cmd!(reset(id: u32, target: String, mode: ResetMode) -> Opened => |s| s.reset(id, &target, mode));
session_cmd!(revert_op(id: u32, target: RevertTarget) -> Reverted => |s| match target {
    RevertTarget::Undo => s.undo(id),
    RevertTarget::Redo => s.redo(id),
    RevertTarget::To { entry } => s.restore_to(id, entry),
});
session_cmd!(op_log(id: u32) -> Vec<OpEntry> => |s| s.op_log(id));
session_cmd!(op_log_maintenance(id: u32, prune: bool) -> OpLogStats => |s| {
    if prune {
        s.op_log_prune(id)
    } else {
        s.op_log_stats(id)
    }
});
session_cmd!(restore_files(id: u32, entry: u64) -> Opened => |s| s.restore_files(id, entry));
session_cmd!(outside_reflog(id: u32, limit: Option<usize>) -> Vec<ReflogEntry> => |s| s.outside_reflog(id, limit));
session_cmd!(has_commit_graph(id: u32) -> bool => |s| s.has_commit_graph(id));
session_cmd!(write_commit_graph(id: u32) -> () => |s| s.write_commit_graph(id));
session_cmd!(compare(id: u32, a: Point, b: Point, mode: CompareMode) -> Comparison => |s| s.compare(id, &a, &b, mode));
session_cmd!(diff_stats(id: u32, target: StatsTarget) -> Vec<FileStat> => |s| match target {
    StatsTarget::Commit { commit } => s.commit_stats(id, &commit),
    StatsTarget::Stash { index } => s.stash_stats(id, index),
    StatsTarget::Compare { from, to } => s.compare_stats(id, &from, &to),
});
session_cmd!(take_version(id: u32, rev: String, path: String) -> Opened => |s| s.take_version(id, &rev, &path));
session_cmd!(file_history(id: u32, path: String, limit: Option<usize>) -> Vec<FileCommit> => |s| s.file_history(id, &path, limit));
session_cmd!(blame_file(id: u32, path: String, rev: Option<String>) -> Vec<BlameLine> => |s| s.blame_file(id, &path, rev.as_deref()));
session_cmd!(repo_refs_extras(id: u32) -> RepoRefsExtras => |s| {
    let open = s.get(id)?;
    let (
        (unity, unity_error),
        (branches, branch_error),
        (stashes, stash_error),
        (lfs, lfs_error),
        (tags, tags_error),
        (stacks, stacks_error),
        (worktrees, worktrees_error),
    ) = std::thread::scope(|scope| {
        let unity = scope.spawn(|| split_result(s.unity_info(id)));
        let branches = scope.spawn(|| split_result(open.repo.branches()));
        let stashes = scope.spawn(|| split_result(open.repo.stashes()));
        let lfs = scope.spawn(|| split_result(s.lfs_info(id)));
        let tags = scope.spawn(|| split_result(s.tags(id)));
        let stacks = scope.spawn(|| split_result(s.branch_stacks(id)));
        let worktrees = split_result(s.worktrees_list(id));
        (
            join_split(unity),
            join_split(branches),
            join_split(stashes),
            join_split(lfs),
            join_split(tags),
            join_split(stacks),
            worktrees,
        )
    });
    Ok(RepoRefsExtras {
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
    })
});
session_cmd!(repo_status_extras(id: u32, include_stats: Option<bool>) -> RepoStatusExtras => |s| {
    let _ = s.get(id)?;
    let ((change_stats, change_stats_error), (proposals, proposals_error)) =
        if include_stats.unwrap_or(true) {
            std::thread::scope(|scope| {
                let proposals = scope.spawn(|| split_result(s.proposals_list(id)));
                let stats = split_result(s.change_stats(id));
                (stats, join_split(proposals))
            })
        } else {
            ((None, None), split_result(s.proposals_list(id)))
        };
    Ok(RepoStatusExtras {
        change_stats,
        change_stats_error,
        proposals,
        proposals_error,
    })
});
session_cmd!(overlap_main_check(id: u32, set: Option<bool>) -> bool => |s| {
    if let Some(on) = set {
        s.set_overlap_main_check(id, on)?;
        Ok(on)
    } else {
        s.overlap_main_check(id)
    }
});
session_cmd!(stale_origin_commits(id: u32, upstream: String) -> Vec<String> => |s| s.stale_origin_commits(id, &upstream));
session_cmd!(proposal_op(id: u32, op: ProposalOp) -> Opened => |s| match op {
    ProposalOp::Approve { proposal_id, message, selected_paths } => {
        s.proposal_approve(id, &proposal_id, message.as_deref(), &selected_paths)
    }
    ProposalOp::Reject { proposal_ids, reason } => s.proposal_reject(id, &proposal_ids, reason.as_deref()),
    ProposalOp::Remove { proposal_id } => s.proposal_remove(id, &proposal_id),
});
session_cmd!(proposal_request_changes(id: u32, proposal_id: String, comment: String, path: Option<String>) -> ProposalSummary => |s| {
    s.proposal_request_changes(id, &proposal_id, &comment, path.as_deref())
});
session_cmd!(propose_from_worktree(id: u32, worktree_path: String, message: String, why: Option<String>, agent: Option<String>) -> ProposalSummary => |s| {
    s.propose_from_worktree(id, Path::new(&worktree_path), &message, why.as_deref(), agent.as_deref())
});
