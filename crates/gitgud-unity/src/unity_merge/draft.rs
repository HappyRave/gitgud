use super::{MergeCheck, RowPick, conflict_merged};
use crate::model::InlineSourcesCache;
use crate::model::cache::{InfoCache, Origin};
use crate::repo::{Error, Repo};
use crate::sync::lock;
use crate::version::Version;

/// Replaces `path`'s draft (or drops it), and what the 3D previews read from the old one.
pub fn set_draft(repo: &Repo, path: &str, bytes: Option<Vec<u8>>) {
    repo.set_draft_raw(path, bytes);
    if let Some(infos) = repo.caches.peek::<InfoCache>() {
        lock(&infos).forget(&Origin::Live("draft"));
    }
    let suffix = format!("@{:?}", Version::Draft);
    if let Some(inline) = repo.caches.peek::<InlineSourcesCache>() {
        lock(&inline).0.retain(|(k, _)| !k.ends_with(&suffix));
    }
}

/// Keeps conflicted `path` merged with `picks` as its draft, read as [`Version::Draft`].
///
/// # Errors
/// [`Error::Refused`] when it can't be merged by property or a pick is stale.
pub fn draft_merge(repo: &Repo, path: &str, picks: &[RowPick]) -> Result<MergeCheck, Error> {
    let (merged, _) = conflict_merged(repo, path, picks)?;
    set_draft(repo, path, Some(merged.text.into_bytes()));
    Ok(MergeCheck {
        unresolved: merged.unresolved,
        issues: merged.issues,
    })
}
