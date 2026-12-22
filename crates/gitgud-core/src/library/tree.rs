use std::collections::HashSet;
use std::path::Path;

use super::{
    AddRepoEntry, LibraryFolder, LibraryRepo, StoreInner, display_path, repo_display_name,
};
use crate::paths::path_key;

/// Adds `entries` not already in the Library; returns how many were added.
pub(super) fn insert_repos(guard: &mut StoreInner, entries: &[AddRepoEntry]) -> usize {
    let mut known: HashSet<String> = guard
        .state
        .repos
        .iter()
        .map(|r| path_key(&r.path))
        .collect();
    let mut added = 0usize;
    for entry in entries {
        let normalized = display_path(Path::new(&entry.path));
        let key = path_key(&normalized);
        if key.is_empty() || !known.insert(key) {
            continue;
        }
        let folder_id = entry
            .folder_path
            .as_deref()
            .and_then(|fp| ensure_folder_path(guard, fp));
        let id_num = alloc_id(&mut guard.next_id);
        let name = entry
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| repo_display_name(&normalized));
        let order = guard
            .state
            .repos
            .iter()
            .filter(|r| r.folder_id == folder_id)
            .map(|r| r.order)
            .max()
            .map_or(0, |m| m + 1);
        guard.state.repos.push(LibraryRepo {
            id: format!("r-{id_num}"),
            name,
            path: normalized,
            folder_id,
            pinned: false,
            order,
            last_opened: None,
            cached: None,
        });
        added += 1;
    }
    added
}

/// Removes the repository at `pos` and closes its saved tab.
pub(super) fn drop_repo_at(guard: &mut StoreInner, pos: usize) {
    let removed_key = path_key(&guard.state.repos.remove(pos).path);
    let tabs = &mut guard.state.tabs;
    tabs.open_paths.retain(|p| path_key(p) != removed_key);
    if tabs
        .active_path
        .as_deref()
        .is_some_and(|p| path_key(p) == removed_key)
    {
        tabs.active_path = None;
    }
}

/// `"Studio / VR"` for folder `VR` inside `Studio`, the form [`ensure_folder_path`] reads.
pub(super) fn folder_label(folders: &[LibraryFolder], folder_id: &str) -> String {
    let mut names = Vec::new();
    let mut cur = Some(folder_id);
    while let Some(id) = cur
        && names.len() <= folders.len()
    {
        let Some(f) = folders.iter().find(|f| f.id == id) else {
            break;
        };
        names.push(f.name.as_str());
        cur = f.parent_id.as_deref();
    }
    names.reverse();
    names.join(" / ")
}

fn ensure_folder_path(guard: &mut StoreInner, folder_path: &str) -> Option<String> {
    let mut parent: Option<String> = None;
    for raw in folder_path.split('/') {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(existing) = guard
            .state
            .folders
            .iter()
            .find(|f| f.parent_id == parent && f.name.eq_ignore_ascii_case(name))
        {
            parent = Some(existing.id.clone());
            continue;
        }
        let id = format!("f-{}", alloc_id(&mut guard.next_id));
        let order = guard
            .state
            .folders
            .iter()
            .filter(|f| f.parent_id == parent)
            .map(|f| f.order)
            .max()
            .map_or(0, |m| m + 1);
        guard.state.folders.push(LibraryFolder {
            id: id.clone(),
            name: name.to_owned(),
            parent_id: parent.clone(),
            order,
        });
        parent = Some(id);
    }
    parent
}

pub(super) fn is_descendant(
    folders: &[LibraryFolder],
    ancestor_id: &str,
    candidate_id: &str,
) -> bool {
    let mut cur = Some(candidate_id);
    let mut hops = 0usize;
    while let Some(id) = cur {
        if id == ancestor_id {
            return true;
        }
        hops += 1;
        if hops > folders.len() {
            break;
        }
        cur = folders
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.parent_id.as_deref());
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub(super) fn reorder_siblings<T>(
    items: &mut [T],
    id_of: impl Fn(&T) -> &str,
    parent_of: impl Fn(&T) -> Option<&str>,
    order_mut: impl Fn(&mut T) -> &mut usize,
    sort_name: impl Fn(&T) -> String,
    target_parent: Option<&str>,
    moved_id: &str,
    target_order: usize,
) -> bool {
    let mut siblings: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent && id_of(item) != moved_id)
        .map(|(i, _)| i)
        .collect();
    siblings.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    let Some(moved_idx) = items.iter().position(|item| id_of(item) == moved_id) else {
        return false;
    };
    let mut prev_all: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent)
        .map(|(i, _)| i)
        .collect();
    prev_all.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    let pos = target_order.min(siblings.len());
    siblings.insert(pos, moved_idx);
    let mut changed = prev_all != siblings;
    for (order, &idx) in siblings.iter().enumerate() {
        let slot = order_mut(&mut items[idx]);
        if *slot != order {
            *slot = order;
            changed = true;
        }
    }
    changed
}

pub(super) fn normalize_orders<T>(
    items: &mut [T],
    parent_of: impl Fn(&T) -> Option<&str>,
    order_mut: impl Fn(&mut T) -> &mut usize,
    sort_name: impl Fn(&T) -> String,
    target_parent: Option<&str>,
) {
    let mut siblings: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent)
        .map(|(i, _)| i)
        .collect();
    siblings.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    for (order, idx) in siblings.into_iter().enumerate() {
        *order_mut(&mut items[idx]) = order;
    }
}

pub(super) fn alloc_id(counter: &mut u64) -> u64 {
    let id = *counter;
    *counter += 1;
    id
}
