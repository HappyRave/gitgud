use std::collections::HashSet;
use std::path::Path;

use super::{
    AddRepoEntry, LibraryFolder, LibraryRepo, StoreInner, display_path, repo_display_name,
};
use crate::paths::path_key;
use crate::repo::Error;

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
        let order = next_order(&guard.state.repos, folder_id.as_deref());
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

/// `name` trimmed, refused when empty or when [`ensure_folder_path`] would read it as two folders.
pub(super) fn folder_name(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Refused("folder name can't be empty".into()));
    }
    if name.contains('/') {
        return Err(Error::Refused("folder name can't contain /".into()));
    }
    Ok(name)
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
        parent = Some(push_folder(guard, name, parent));
    }
    parent
}

/// Adds folder `name` last under `parent_id`; returns its id.
pub(super) fn push_folder(guard: &mut StoreInner, name: &str, parent_id: Option<String>) -> String {
    let id = format!("f-{}", alloc_id(&mut guard.next_id));
    let order = next_order(&guard.state.folders, parent_id.as_deref());
    guard.state.folders.push(LibraryFolder {
        id: id.clone(),
        name: name.to_owned(),
        parent_id,
        order,
    });
    id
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

/// A folder or repository, which has a place among the others in its folder.
pub(super) trait Placed {
    fn parent(&self) -> Option<&str>;
    fn name(&self) -> &str;
    fn order(&self) -> usize;
    fn set_order(&mut self, order: usize);
}

impl Placed for LibraryFolder {
    fn parent(&self) -> Option<&str> {
        self.parent_id.as_deref()
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn order(&self) -> usize {
        self.order
    }
    fn set_order(&mut self, order: usize) {
        self.order = order;
    }
}

impl Placed for LibraryRepo {
    fn parent(&self) -> Option<&str> {
        self.folder_id.as_deref()
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn order(&self) -> usize {
        self.order
    }
    fn set_order(&mut self, order: usize) {
        self.order = order;
    }
}

/// The items in folder `parent`, by index, in the order shown.
fn siblings<T: Placed>(items: &[T], parent: Option<&str>) -> Vec<usize> {
    let mut found: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].parent() == parent)
        .collect();
    found.sort_by_key(|&i| (items[i].order(), items[i].name().to_lowercase()));
    found
}

fn next_order<T: Placed>(items: &[T], parent: Option<&str>) -> usize {
    let last = items.iter().filter(|x| x.parent() == parent);
    last.map(T::order).max().map_or(0, |m| m + 1)
}

/// Moves the item at `moved` to place `target` in its folder. Returns whether anything changed.
pub(super) fn reorder_siblings<T: Placed>(items: &mut [T], moved: usize, target: usize) -> bool {
    let before = siblings(items, items[moved].parent());
    let mut after: Vec<usize> = before.iter().copied().filter(|&i| i != moved).collect();
    after.insert(target.min(after.len()), moved);
    number(items, &after) || before != after
}

/// Numbers the items in folder `parent` from 0, in the order shown.
pub(super) fn normalize_orders<T: Placed>(items: &mut [T], parent: Option<&str>) {
    number(items, &siblings(items, parent));
}

fn number<T: Placed>(items: &mut [T], order: &[usize]) -> bool {
    let mut changed = false;
    for (n, &i) in order.iter().enumerate() {
        changed |= items[i].order() != n;
        items[i].set_order(n);
    }
    changed
}

fn alloc_id(counter: &mut u64) -> u64 {
    let id = *counter;
    *counter += 1;
    id
}
