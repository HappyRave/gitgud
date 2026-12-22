use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use super::mesh_asset::{mesh_asset_to_glb, mesh_documents};
use crate::cli::GitCli;
use crate::image::preview_permit;
use crate::repo::{Error, Repo};
use crate::sync::lock;
use crate::version::Version;

/// Keep at least the active scene however big; older ones drop past the byte budget.
const KEPT_INLINE_SOURCES: usize = 1;
/// More files are kept, least recently used dropped first, while their text stays under this.
const KEPT_INLINE_BYTES: usize = 128 << 20;

/// A file being read for its inline meshes, or read: requests for the same file wait
/// on its slot, others go ahead.
pub type InlineSlot = Arc<Mutex<Option<Arc<InlineSource>>>>;

#[derive(Default)]
pub struct InlineSourcesCache(pub Vec<(String, InlineSlot)>);

/// A scene, prefab or Mesh `.asset` read for its meshes, with where each Mesh document is.
pub struct InlineSource {
    text: String,
    meshes: HashMap<String, Range<usize>>,
}

impl InlineSource {
    fn new(bytes: Vec<u8>) -> Self {
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let meshes = mesh_documents(&text);
        Self { text, meshes }
    }

    /// The Mesh document with `fileID` `id`.
    fn mesh(&self, id: &str) -> Option<&str> {
        self.meshes.get(id).map(|r| &self.text[r.clone()])
    }

    /// Mesh `id` of this file (`path`) as GLB.
    fn glb(&self, path: &str, id: &str) -> Result<Vec<u8>, Error> {
        let doc = self
            .mesh(id)
            .ok_or_else(|| Error::Refused(format!("{path} has no Mesh &{id}")))?;
        mesh_asset_to_glb(doc).map_err(|e| Error::Read(format!("{path} › Mesh &{id}: {e}")))
    }
}

/// The Mesh document `id` stored inside the scene or prefab `path` at `version`,
/// as GLB.
///
/// # Errors
/// [`Error::Refused`] when the file isn't in that version or has no such Mesh;
/// [`Error::Read`] when the mesh can't be converted.
pub fn inline_mesh(
    repo: &Repo,
    git: Option<&GitCli>,
    path: &str,
    version: &Version,
    id: &str,
) -> Result<Vec<u8>, Error> {
    let source = inline_source(repo, git, path, version)?;
    let _permit = preview_permit();
    source.glb(path, id)
}

/// Several Mesh documents of the scene or prefab `path` at `version` in one
/// answer, in the order of `ids`: per mesh a status byte (1: GLB, 0: why it
/// couldn't be read), then the `fileID` and the GLB or the reason, each as a
/// little-endian `u32` length and its bytes.
///
/// # Errors
/// [`Error::Refused`] when the file isn't in that version.
pub fn inline_meshes(
    repo: &Repo,
    git: Option<&GitCli>,
    path: &str,
    version: &Version,
    ids: &[&str],
) -> Result<Vec<u8>, Error> {
    fn put(out: &mut Vec<u8>, bytes: &[u8]) {
        let len = u32::try_from(bytes.len()).expect("a mesh is under 4 GiB");
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    let source = inline_source(repo, git, path, version)?;
    let _permit = preview_permit();
    let mut out = Vec::new();
    for id in ids {
        let (ok, payload) = match source.glb(path, id) {
            Ok(glb) => (1u8, glb),
            Err(e) => (0u8, e.to_string().into_bytes()),
        };
        out.push(ok);
        put(&mut out, id.as_bytes());
        put(&mut out, &payload);
    }
    Ok(out)
}

/// The scene or prefab `path` at `version`, indexed for its meshes; kept for both
/// sides of a compare, since a scene's meshes are requested all at once.
fn inline_source(
    repo: &Repo,
    git: Option<&GitCli>,
    path: &str,
    version: &Version,
) -> Result<Arc<InlineSource>, Error> {
    let key = format!("{path}@{version:?}");
    let cache = repo.caches.get::<InlineSourcesCache>();
    let slot = {
        let mut kept = lock(&cache);
        let slot = match kept.0.iter().position(|(k, _)| *k == key) {
            Some(at) => kept.0.remove(at).1,
            None => InlineSlot::default(),
        };
        kept.0.push((key, slot.clone()));
        slot
    };
    // Held while loading, so the burst of requests for this file reads it once.
    let mut source = lock(&slot);
    if let Some(s) = source.as_ref() {
        return Ok(s.clone());
    }
    let loaded = repo.file_at(path, version).and_then(|raw| {
        repo.lfs_resolve_with_fetch(git, path, raw, crate::lfs::AUTO_FETCH_MAX_BYTES)
    });
    let bytes = match loaded {
        Ok(bytes) => bytes,
        Err(e) => {
            drop(source);
            let mut kept = lock(&cache);
            kept.0.retain(|(_, s)| {
                !(Arc::ptr_eq(s, &slot) && s.try_lock().is_ok_and(|g| g.is_none()))
            });
            return Err(e);
        }
    };
    let s = {
        let _permit = preview_permit();
        Arc::new(InlineSource::new(bytes))
    };
    *source = Some(s.clone());
    drop(source);
    {
        let mut kept = lock(&cache);
        let mut total = 0;
        for at in (0..kept.0.len()).rev() {
            total += kept.0[at]
                .1
                .try_lock()
                .ok()
                .and_then(|g| g.as_ref().map(|g| g.text.len()))
                .unwrap_or(0);
            if at + KEPT_INLINE_SOURCES < kept.0.len() && total > KEPT_INLINE_BYTES {
                kept.0.drain(..=at);
                break;
            }
        }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::super::mesh_asset::tri_mesh;
    use super::*;

    #[test]
    fn indexes_the_mesh_documents_of_a_scene() {
        let text = format!(
            "{}--- !u!43 &99 stripped\nMesh:\n--- !u!1 &7\nGameObject:\n  m_Name: A\n{}",
            tri_mesh("7"),
            tri_mesh("70")
        );
        let source = InlineSource::new(text.clone().into_bytes());
        assert_eq!(source.meshes.len(), 3, "the GameObject &7 isn't a mesh");
        assert_eq!(source.mesh("7").unwrap(), tri_mesh("7"));
        assert_eq!(
            source.mesh("99").unwrap(),
            "--- !u!43 &99 stripped\nMesh:\n"
        );
        assert_eq!(source.mesh("70").unwrap(), tri_mesh("70"));
        assert!(text.ends_with(source.mesh("70").unwrap()));
        assert!(source.mesh("1").is_none());
    }
}
