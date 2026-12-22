use std::collections::{BTreeSet, HashMap, HashSet};

use super::{extension, fetch_objects};
use crate::cli::GitCli;
use crate::lfs::{lfs_is_hydrated, lfs_object_path, parse_lfs_pointer};
use crate::repo::{Error, Repo};
use crate::task::Cancel;

/// Unity YAML and JSON assets whose GUID references are followed.
pub(super) const REFERENCING: &[&str] = &[
    "unity",
    "prefab",
    "mat",
    "asset",
    "controller",
    "overridecontroller",
    "anim",
    "mask",
    "spriteatlas",
    "spriteatlasv2",
    "playable",
    "signal",
    "lighting",
    "shadergraph",
    "shadersubgraph",
    "physicmaterial",
    "physicsmaterial2d",
    "terrainlayer",
    "mixer",
    "brush",
    "preset",
    "guiskin",
    "fontsettings",
    "flare",
    "rendertexture",
    "cubemap",
    "vfx",
    "vfxoperator",
    "vfxblock",
    "inputactions",
    "asmdef",
];

const WALK_CHUNK_BYTES: usize = 64 * 1024;
const WALK_OVERLAP_BYTES: usize = 64;

/// Follows GUID references, remembering each file's so several walks share the reads.
pub(super) struct Walk<'a> {
    pub(super) git: &'a GitCli,
    pub(super) repo: &'a Repo,
    pub(super) lfs: &'a HashMap<&'a str, u64>,
    pub(super) cancel: &'a Cancel,
    pub(super) resolve: &'a dyn Fn(&str) -> Option<String>,
    pub(super) edges: HashMap<String, Vec<String>>,
    /// LFS sources already downloaded once to be read.
    pub(super) tried: HashSet<String>,
    pub(super) fetched: usize,
}

impl Walk<'_> {
    /// Extracts referenced GUIDs from `path` using bounded streaming reads (`None` when it is
    /// a pointer to an LFS object that is not yet hydrated).
    fn read_guids(&self, path: &str) -> Option<Vec<String>> {
        use std::io::Read;
        let full = self.repo.root().join(path);
        let mut file = std::fs::File::open(full).ok()?;
        let mut head = [0u8; 256];
        let n = file.read(&mut head).ok()?;
        if n == 0 {
            return Some(Vec::new());
        }
        if let Some((oid, _)) = parse_lfs_pointer(&head[..n]) {
            if !lfs_is_hydrated(self.repo, &oid) {
                return None;
            }
            file = std::fs::File::open(lfs_object_path(self.repo, &oid)).ok()?;
            let m = file.read(&mut head).ok()?;
            if m == 0 || !readable(&head[..m]) {
                return Some(Vec::new());
            }
            return Some(stream_guids(path, &head[..m], file));
        }
        if !readable(&head[..n]) {
            return Some(Vec::new());
        }
        Some(stream_guids(path, &head[..n], file))
    }

    /// Reads what `path` references into [`Self::edges`], or returns the LFS sources
    /// to download first.
    fn read_edges(&mut self, path: &str) -> Vec<String> {
        if self.edges.contains_key(path) {
            return Vec::new();
        }
        let mut sources = vec![format!("{path}.meta")];
        if REFERENCING.contains(&extension(path).as_str()) {
            sources.push(path.to_owned());
        }
        let mut out = Vec::new();
        let mut waiting = Vec::new();
        for source in sources {
            match self.read_guids(&source) {
                Some(found) => {
                    for g in found {
                        if let Some(target) = (self.resolve)(&g) {
                            out.push(target);
                        }
                    }
                }
                None if self.lfs.contains_key(source.as_str()) && !self.tried.contains(&source) => {
                    waiting.push(source);
                }
                None => {}
            }
        }
        if waiting.is_empty() {
            out.sort_unstable();
            out.dedup();
            self.edges.insert(path.to_owned(), out);
        }
        waiting
    }

    /// Every file reached from `roots`, downloading LFS-stored referencing files (scenes,
    /// prefabs, materials...) into the store as they're reached so their references count too.
    pub(super) fn reach(&mut self, roots: Vec<String>) -> Result<BTreeSet<String>, Error> {
        let mut reached = BTreeSet::new();
        let mut todo = roots;
        loop {
            let mut waiting = Vec::new();
            let mut blocked = Vec::new();
            while let Some(path) = todo.pop() {
                if self.cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                if !reached.insert(path.clone()) {
                    continue;
                }
                let wait = self.read_edges(&path);
                if wait.is_empty() {
                    todo.extend(
                        self.edges[&path]
                            .iter()
                            .filter(|p| !reached.contains(*p))
                            .cloned(),
                    );
                } else {
                    waiting.extend(wait);
                    blocked.push(path);
                }
            }
            if blocked.is_empty() {
                return Ok(reached);
            }
            waiting.sort_unstable();
            waiting.dedup();
            fetch_objects(self.git, self.repo, &waiting, None, self.cancel)?;
            self.fetched += waiting.len();
            self.tried.extend(waiting);
            for path in blocked {
                reached.remove(&path);
                todo.push(path);
            }
        }
    }
}

/// Every GUID written in `text`: `guid: …` in YAML, `"guid": "…"` / `m_GUID` in JSON.
pub(super) fn guids(text: &[u8]) -> Vec<&str> {
    let mut out = Vec::new();
    for needle in [&b"guid"[..], b"GUID"] {
        for found in memchr::memmem::find_iter(text, needle) {
            let mut i = found + 4;
            while i < text.len() && matches!(text[i], b'"' | b'\'' | b' ' | b':' | b'\t') {
                i += 1;
            }
            let end = i + 32;
            if end <= text.len()
                && text[i..end].iter().all(u8::is_ascii_hexdigit)
                && text.get(end).is_none_or(|c| !c.is_ascii_hexdigit())
                && let Ok(g) = std::str::from_utf8(&text[i..end])
            {
                out.push(g);
            }
        }
    }
    out
}

/// Whether `bytes` is text that can name GUIDs: Unity YAML or JSON, not a binary asset.
pub(super) fn readable(bytes: &[u8]) -> bool {
    let head = bytes.trim_ascii_start();
    head.starts_with(b"%YAML") || head.starts_with(b"{") || head.starts_with(b"fileFormatVersion")
}

/// Every GUID in `head` and the rest of `file`, read in chunks, each once and in order.
pub(super) fn stream_guids(path: &str, head: &[u8], mut file: std::fs::File) -> Vec<String> {
    use std::io::Read;
    let mut found = Vec::new();
    let mut seen = HashSet::<String>::new();
    let mut buf = head.to_vec();
    loop {
        for g in guids(&buf) {
            if !seen.contains(g) {
                seen.insert(g.to_owned());
                found.push(g.to_owned());
            }
        }
        let overlap = buf.len().min(WALK_OVERLAP_BYTES);
        let tail_start = buf.len() - overlap;
        buf.copy_within(tail_start.., 0);
        buf.truncate(overlap);
        let old_len = buf.len();
        buf.resize(old_len + WALK_CHUNK_BYTES, 0);
        match file.read(&mut buf[old_len..]) {
            Ok(0) => break,
            Ok(n) => buf.truncate(old_len + n),
            Err(e) => {
                eprintln!("gitgud: partial LFS stopped reading {path}: {e}");
                break;
            }
        }
    }
    found
}
