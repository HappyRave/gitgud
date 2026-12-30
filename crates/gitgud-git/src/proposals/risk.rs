use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use super::RiskFlag;
use crate::cli::GitCli;
use crate::diff::is_binary;
use crate::lfs;
use crate::repo::{Repo, Status};
use crate::unity_meta::{MetaIssueKind, check_meta_issues, forget_guid_index};

pub(super) fn compute_risk_flags(
    repo: &Repo,
    git: &GitCli,
    status: &Status,
    only_paths: Option<&BTreeSet<String>>,
) -> Vec<RiskFlag> {
    // The MCP server keeps one repo open for hours, with no watcher to do this.
    forget_guid_index(repo);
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
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = Vec::with_capacity(8192);
    file.take(8192).read_to_end(&mut head).ok()?;
    Some((head, len))
}
