use std::collections::HashMap;
use std::sync::Arc;

use super::{MergeCheck, RowPick, conflict_merged};
use crate::image::Version;
use crate::model::InlineSourcesCache;
use crate::model::cache::{InfoCache, Origin};
use crate::repo::{Error, Repo};
use crate::sync::lock;

#[derive(Default, Clone)]
struct DraftsCache(HashMap<String, Arc<Vec<u8>>>);

impl Repo {
    /// `path`'s unsaved property merge result, when one was drafted.
    pub(crate) fn draft(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        let drafts = self.caches.get_carry::<DraftsCache>(false);
        lock(&drafts).0.get(path).cloned()
    }

    pub(crate) fn clear_drafts(&self) {
        if let Some(drafts) = self.caches.peek::<DraftsCache>() {
            lock(&drafts).0.clear();
        }
    }

    /// Replaces `path`'s draft (or drops it), and what the 3D previews read from the old one.
    pub(crate) fn set_draft(&self, path: &str, bytes: Option<Vec<u8>>) {
        let drafts_slot = self.caches.get_carry::<DraftsCache>(false);
        let mut drafts = lock(&drafts_slot);
        match bytes {
            Some(b) => drafts.0.insert(path.to_owned(), Arc::new(b)),
            None => drafts.0.remove(path),
        };
        drop(drafts);
        if let Some(infos) = self.caches.peek::<InfoCache>() {
            lock(&infos).forget(&Origin::Live("draft"));
        }
        let suffix = format!("@{:?}", Version::Draft);
        if let Some(inline) = self.caches.peek::<InlineSourcesCache>() {
            lock(&inline).0.retain(|(k, _)| !k.ends_with(&suffix));
        }
    }
}

/// Keeps conflicted `path` merged with `picks` as its draft, read as [`Version::Draft`].
///
/// # Errors
/// [`Error::Refused`] when it can't be merged by property or a pick is stale.
pub fn draft_merge(repo: &Repo, path: &str, picks: &[RowPick]) -> Result<MergeCheck, Error> {
    let (merged, _) = conflict_merged(repo, path, picks)?;
    repo.set_draft(path, Some(merged.text.into_bytes()));
    Ok(MergeCheck {
        unresolved: merged.unresolved,
        issues: merged.issues,
    })
}
