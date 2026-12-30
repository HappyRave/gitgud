use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::branches::reject_option_like;
use crate::cli::GitCli;
use crate::progress::{Cancel, Progress};
use crate::remote_url::HostKind;
use crate::repo::{Error, Repo, read_err};

const LFS_HEADER: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
const LFS_HEADER_CRLF: &[u8] = b"version https://git-lfs.github.com/spec/v1\r\n";

/// Blobs above this are never pointer files, so they needn't be read to know.
pub(crate) const MAX_POINTER_BYTES: u64 = 512;

/// Whether `bytes` start like an LFS pointer file (LF or CRLF line ends): a
/// cheap test before [`parse_lfs_pointer`].
#[must_use]
pub(crate) fn has_lfs_header(bytes: &[u8]) -> bool {
    bytes.starts_with(LFS_HEADER) || bytes.starts_with(LFS_HEADER_CRLF)
}

/// Maximum LFS object size (25 MiB) auto-fetched on demand when previewed.
pub const AUTO_FETCH_MAX_BYTES: u64 = 25 * 1024 * 1024;

/// Git LFS status and host lock support for a repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LfsInfo {
    pub installed: bool,
    pub version: Option<String>,
    /// Whether any attributes file sends files through LFS.
    pub tracked: bool,
    pub supports_locks: bool,
    pub locks_unsupported_reason: Option<String>,
}

/// An active Git LFS file lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LfsLock {
    pub id: String,
    pub path: String,
    pub owner: String,
    pub locked_at: String,
    pub ours: bool,
}

/// Local Git LFS object cache statistics and dry-run prune preview.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LfsCacheStats {
    pub object_count: u64,
    pub total_bytes: u64,
    pub prunable_count: u64,
    pub prunable_bytes: u64,
}

#[derive(Deserialize)]
struct RawLockOwner {
    name: Option<String>,
}

#[derive(Deserialize)]
struct RawLock {
    id: Option<String>,
    path: String,
    owner: Option<RawLockOwner>,
    locked_at: Option<String>,
}

impl RawLock {
    fn into_lock(self, is_ours: impl FnOnce(&str) -> bool) -> LfsLock {
        let owner = self
            .owner
            .and_then(|o| o.name)
            .unwrap_or_else(|| "unknown".into());
        LfsLock {
            id: self.id.unwrap_or_default(),
            path: self.path.replace('\\', "/"),
            ours: is_ours(&owner),
            owner,
            locked_at: self.locked_at.unwrap_or_default(),
        }
    }
}

/// Returns true when `bytes` is a Git LFS pointer file.
#[must_use]
pub fn is_lfs_pointer(bytes: &[u8]) -> bool {
    has_lfs_header(bytes) && bytes.windows(11).any(|w| w == b"oid sha256:")
}

/// Parses a Git LFS pointer file into `(sha256_hex, size_bytes)`.
#[must_use]
pub fn parse_lfs_pointer(bytes: &[u8]) -> Option<(String, u64)> {
    if !has_lfs_header(bytes) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut oid = None;
    let mut size = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("oid sha256:") {
            let hex = rest.trim();
            if is_sha256_hex(hex) {
                oid = Some(hex.to_ascii_lowercase());
            }
        } else if let Some(rest) = line.strip_prefix("size ") {
            size = rest.trim().parse::<u64>().ok();
        }
    }
    Some((oid?, size?))
}

/// The pointer blob `id` holds, as [`parse_lfs_pointer`]; `None` for any other object, or
/// one that isn't here.
///
/// # Errors
/// [`Error::Read`] when a blob small enough to be a pointer can't be read.
pub fn lfs_pointer_blob(
    repo: &gix::Repository,
    id: &gix::hash::oid,
) -> Result<Option<(String, u64)>, Error> {
    let small = repo
        .find_header(id)
        .is_ok_and(|h| h.kind() == gix::object::Kind::Blob && h.size() <= MAX_POINTER_BYTES);
    if !small {
        return Ok(None);
    }
    let blob = repo.find_blob(id).map_err(read_err)?;
    Ok(parse_lfs_pointer(&blob.data))
}

/// Path in the LFS store where `oid` lives when hydrated locally.
#[must_use]
pub fn lfs_object_path(repo: &Repo, oid: &str) -> PathBuf {
    if !is_sha256_hex(oid) {
        return repo.lfs_objects().join("invalid");
    }
    let lower = oid.to_ascii_lowercase();
    repo.lfs_objects()
        .join(&lower[..2])
        .join(&lower[2..4])
        .join(&lower)
}

/// Returns true when the LFS object for `oid` is already downloaded in the local cache.
#[must_use]
pub fn lfs_is_hydrated(repo: &Repo, oid: &str) -> bool {
    is_sha256_hex(oid) && lfs_object_path(repo, oid).is_file()
}

/// Downloads a single LFS object into `.git/lfs/objects` via `git lfs smudge` without
/// buffering the payload into memory or rewriting working-tree files. Returns `true` if
/// newly downloaded or `false` if already present locally.
///
/// # Errors
/// [`Error::Refused`] for an invalid OID, [`Error::Cancelled`] on cancel, or
/// [`Error::Command`] when `git lfs smudge` fails.
pub fn lfs_fetch_object_with_progress(
    git: &GitCli,
    repo: &Repo,
    oid: &str,
    size: u64,
    path: Option<&str>,
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<bool, Error> {
    let oid = oid.trim();
    if !is_sha256_hex(oid) {
        return Err(Error::Refused(format!("invalid LFS oid: {oid}")));
    }
    let lower = oid.to_ascii_lowercase();
    if lfs_is_hydrated(repo, &lower) {
        return Ok(false);
    }

    let pointer =
        format!("version https://git-lfs.github.com/spec/v1\noid sha256:{lower}\nsize {size}\n");
    let mut args = vec![
        "-c",
        "lfs.fetchinclude=",
        "-c",
        "lfs.fetchexclude=",
        "lfs",
        "smudge",
    ];
    if let Some(p) = path.filter(|s| !s.is_empty()) {
        let p = crate::branches::reject_option_like(p, "LFS path")?;
        args.push("--");
        args.push(p);
    }
    git.run_lfs_smudge_with_progress(repo.root(), &args, &pointer, size, on_progress, cancel)?;

    if !lfs_is_hydrated(repo, &lower) {
        return Err(Error::Command {
            command: "git lfs smudge".into(),
            message: format!(
                "LFS object {} was not downloaded into local cache",
                &lower[..12]
            ),
        });
    }
    Ok(true)
}

/// As [`lfs_fetch_object_with_progress`], silent and uncancellable.
///
/// # Errors
/// As [`lfs_fetch_object_with_progress`].
pub fn lfs_fetch_object(
    git: &GitCli,
    repo: &Repo,
    oid: &str,
    size: u64,
    path: Option<&str>,
) -> Result<bool, Error> {
    lfs_fetch_object_with_progress(git, repo, oid, size, path, &mut |_| {}, &Cancel::default())
}

/// Collects LFS installation, use, and remote lock support.
///
/// # Errors
/// [`Error::Read`] when the index or an attributes blob can't be read.
pub fn lfs_info(git: &GitCli, repo: &Repo) -> Result<LfsInfo, Error> {
    let version = git.lfs_version().map(str::to_owned);
    let installed = version.is_some();

    let (supports_locks, locks_unsupported_reason) =
        match locks_unsupported_reason(repo.primary_host()) {
            Some(reason) => (false, Some(reason.to_owned())),
            None if repo.primary_host() == HostKind::None => (
                false,
                Some("Add a GitHub or self-hosted LFS remote to use file locks".into()),
            ),
            None => (supports_locks(git, repo), None),
        };

    Ok(LfsInfo {
        installed,
        version,
        tracked: tracks_lfs(repo)?,
        supports_locks,
        locks_unsupported_reason,
    })
}

/// Whether git-lfs is here and the repo's remote can keep locks.
#[must_use]
pub fn supports_locks(git: &GitCli, repo: &Repo) -> bool {
    let host = repo.primary_host();
    host != HostKind::None
        && locks_unsupported_reason(host).is_none()
        && git.lfs_version().is_some()
}

/// Lists active LFS locks from the remote via `git lfs locks --json`.
/// Returns an empty list immediately on Bitbucket Cloud or when no remote is configured.
///
/// # Errors
/// [`Error::Command`] when `git lfs locks` fails unexpectedly.
pub fn lfs_locks_list(git: &GitCli, repo: &Repo) -> Result<Vec<LfsLock>, Error> {
    if locks_unsupported_reason(repo.primary_host()).is_some()
        || repo.primary_remote_url().is_none()
    {
        return Ok(Vec::new());
    }
    // The server says which locks are ours: lock owners are host logins, which
    // needn't match git's user.name.
    let verify = ["lfs", "locks", "--verify", "--json"];
    let (code, stdout, stderr) = git.run_status(repo.root(), &verify, None)?;
    if code == 0 {
        // git-lfs says "none", and that all went well, when the server refuses to verify.
        let verified = parse_verified_locks_json(&stdout)?;
        if !verified.is_empty() {
            return Ok(verified);
        }
    } else {
        let verify_msg = crate::cli::failure_message(&stdout, &stderr);
        let lower = verify_msg.to_ascii_lowercase();
        if lower.contains("is not a git command") || lower.contains("invalid remote name") {
            return Ok(Vec::new());
        }
        let verify_unsupported = lower.contains("404")
            || lower.contains("405")
            || lower.contains("501")
            || lower.contains("not implemented")
            || lower.contains("not supported")
            || lower.contains("unknown flag")
            || lower.contains("unknown shorthand flag");
        if !verify_unsupported {
            return Err(crate::cli::command_error(&verify, verify_msg));
        }
    }
    // Servers without the verify endpoint: matched by name.
    let (code, stdout, stderr) = git.run_status(repo.root(), &["lfs", "locks", "--json"], None)?;
    if code != 0 {
        let msg = crate::cli::failure_message(&stdout, &stderr);
        if msg.contains("is not a git command") || msg.contains("Invalid remote name") {
            return Ok(Vec::new());
        }
        return Err(crate::cli::command_error(&["lfs", "locks", "--json"], msg));
    }

    let me = read_user_name(git, repo.root());
    parse_locks_json(&stdout, me.as_deref())
}

/// Parses `git lfs locks --verify --json` output (`{"ours": [...], "theirs": [...]}`).
///
/// # Errors
/// [`Error::Read`] if JSON is invalid.
pub fn parse_verified_locks_json(json_str: &str) -> Result<Vec<LfsLock>, Error> {
    #[derive(Deserialize)]
    struct Verified {
        #[serde(default)]
        ours: Option<Vec<RawLock>>,
        #[serde(default)]
        theirs: Option<Vec<RawLock>>,
    }
    let v: Verified = serde_json::from_str(json_str.trim())
        .map_err(|e| Error::Read(format!("LFS locks JSON: {e}")))?;
    let side = |locks: Option<Vec<RawLock>>, ours: bool| {
        let locks = locks.unwrap_or_default().into_iter();
        locks.map(move |r| r.into_lock(|_| ours))
    };
    Ok(side(v.ours, true).chain(side(v.theirs, false)).collect())
}

/// Parses `git lfs locks --json` output into [`LfsLock`] values.
///
/// # Errors
/// [`Error::Read`] if JSON is invalid.
pub fn parse_locks_json(json_str: &str, current_user: Option<&str>) -> Result<Vec<LfsLock>, Error> {
    let trimmed = json_str.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    let raw: Vec<RawLock> =
        serde_json::from_str(trimmed).map_err(|e| Error::Read(format!("LFS locks JSON: {e}")))?;
    let me = current_user.filter(|me| !me.is_empty());
    Ok(raw
        .into_iter()
        .map(|r| r.into_lock(|owner| me.is_some_and(|me| me.eq_ignore_ascii_case(owner))))
        .collect())
}

/// Locks `path` via `git lfs lock`.
///
/// # Errors
/// [`Error::Refused`] on Bitbucket Cloud or [`Error::Command`] on failure.
pub fn lfs_lock(git: &GitCli, repo: &Repo, path: &str) -> Result<(), Error> {
    if let Some(reason) = locks_unsupported_reason(repo.primary_host()) {
        return Err(Error::Refused(reason.into()));
    }
    let path = reject_option_like(path, "path")?;
    git.run(repo.root(), &["lfs", "lock", path], None).map(drop)
}

/// Unlocks `path` via `git lfs unlock [--force]`.
///
/// # Errors
/// [`Error::Refused`] on Bitbucket Cloud or Azure DevOps, or [`Error::Command`] on failure.
pub fn lfs_unlock(git: &GitCli, repo: &Repo, path: &str, force: bool) -> Result<(), Error> {
    if let Some(reason) = locks_unsupported_reason(repo.primary_host()) {
        return Err(Error::Refused(reason.into()));
    }
    let path = reject_option_like(path, "path")?;
    let args: &[&str] = if force {
        &["lfs", "unlock", "--force", path]
    } else {
        &["lfs", "unlock", path]
    };
    git.run(repo.root(), args, None).map(drop)
}

/// Returns locks held by `ours == true` whose paths were touched by unpushed commits on `branch` -> `remote/remote_branch`.
///
/// # Errors
/// [`Error::Command`] if listing locks or diffing commits fails.
pub fn locks_in_push(
    git: &GitCli,
    repo: &Repo,
    remote: &str,
    remote_branch: &str,
    branch: &str,
) -> Result<Vec<LfsLock>, Error> {
    if locks_unsupported_reason(repo.primary_host()).is_some() {
        return Ok(Vec::new());
    }
    let locks = lfs_locks_list(git, repo)?;
    let ours: Vec<LfsLock> = locks.into_iter().filter(|l| l.ours).collect();
    if ours.is_empty() {
        return Ok(Vec::new());
    }

    let remote_ref = format!("refs/remotes/{remote}/{remote_branch}");
    let has_remote_ref =
        git.run_status(
            repo.root(),
            &["rev-parse", "--verify", "--quiet", &remote_ref],
            None,
        )?
        .0 == 0;
    if !has_remote_ref {
        // First push of branch: return all locks currently held by us.
        return Ok(ours);
    }

    let range = format!("{remote_ref}...{branch}");
    let changed = git.run(
        repo.root(),
        &["diff", "--name-only", "--no-renames", "-z", &range, "--"],
        None,
    )?;
    let touched: BTreeSet<&str> = changed.split('\0').filter(|p| !p.is_empty()).collect();
    Ok(ours
        .into_iter()
        .filter(|l| touched.contains(l.path.as_str()))
        .collect())
}

/// Measures the LFS store's size, and what [`lfs_prune`] would free without the oids in `keep`.
///
/// # Errors
/// [`Error::Read`] or [`Error::Command`] if inspecting the LFS cache fails.
pub fn lfs_cache_stats(
    git: &GitCli,
    repo: &Repo,
    keep: &HashSet<String>,
) -> Result<LfsCacheStats, Error> {
    let sizes = lfs_object_sizes(repo);
    let prunable = prunable_lfs_oids(git, repo, &sizes, keep)?;
    Ok(cache_stats(&sizes, &prunable))
}

/// Deletes the local LFS objects `git lfs prune` would, except those in `keep`, and
/// returns updated stats.
///
/// # Errors
/// [`Error::Command`] when `git lfs prune` fails, [`Error::Read`] when an object can't be deleted.
pub fn lfs_prune(
    git: &GitCli,
    repo: &Repo,
    keep: &HashSet<String>,
) -> Result<LfsCacheStats, Error> {
    let mut sizes = lfs_object_sizes(repo);
    for oid in prunable_lfs_oids(git, repo, &sizes, keep)? {
        match fs::remove_file(lfs_object_path(repo, &oid)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(read_err(e)),
        }
        sizes.remove(&oid);
    }
    Ok(cache_stats(&sizes, &HashSet::new()))
}

fn lfs_object_sizes(repo: &Repo) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();
    collect_lfs_objects(repo.lfs_objects(), &mut sizes);
    sizes
}

fn cache_stats(sizes: &HashMap<String, u64>, prunable: &HashSet<String>) -> LfsCacheStats {
    LfsCacheStats {
        object_count: sizes.len() as u64,
        total_bytes: sizes.values().sum(),
        prunable_count: prunable.len() as u64,
        prunable_bytes: prunable.iter().filter_map(|oid| sizes.get(oid)).sum(),
    }
}

fn prunable_lfs_oids(
    git: &GitCli,
    repo: &Repo,
    sizes: &HashMap<String, u64>,
    keep: &HashSet<String>,
) -> Result<HashSet<String>, Error> {
    if sizes.is_empty() {
        return Ok(HashSet::new());
    }
    // Into a pipe, git-lfs only lists the last object unless progress is forced.
    let force = "lfs.forceprogress=true";
    let args = ["-c", force, "lfs", "prune", "--dry-run", "--verbose"];
    let listing = git.run(repo.root(), &args, None)?;
    let mut oids = parse_lfs_prune_dry_run(&listing);
    oids.retain(|oid| sizes.contains_key(oid) && !keep.contains(oid));
    Ok(oids)
}

fn collect_lfs_objects(dir: &Path, oid_sizes: &mut HashMap<String, u64>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_lfs_objects(&path, oid_sizes);
        } else if meta.is_file()
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
            && is_sha256_hex(name)
        {
            oid_sizes.insert(name.to_ascii_lowercase(), meta.len());
        }
    }
}

fn locks_unsupported_reason(host: HostKind) -> Option<&'static str> {
    match host {
        HostKind::Bitbucket => Some("Bitbucket Cloud does not support Git LFS file locking"),
        HostKind::AzureDevOps => Some("Azure Repos does not support Git LFS file locking"),
        _ => None,
    }
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The oids `git lfs prune --dry-run --verbose` lists.
fn parse_lfs_prune_dry_run(stdout: &str) -> HashSet<String> {
    stdout
        .split(|c: char| !c.is_ascii_hexdigit())
        .filter(|token| is_sha256_hex(token))
        .map(str::to_ascii_lowercase)
        .collect()
}

fn tracks_lfs(repo: &Repo) -> Result<bool, Error> {
    let gix = repo.gix();
    let files = [
        repo.root().join(".gitattributes"),
        gix.common_dir().join("info/attributes"),
    ];
    if files
        .iter()
        .any(|f| fs::read(f).is_ok_and(|b| has_lfs_filter(&b)))
    {
        return Ok(true);
    }
    let index = repo.cached_index()?;
    for e in index.entries() {
        if e.path(&index).ends_with(b"/.gitattributes") && has_lfs_filter(&repo.blob(e.id)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the attributes file `bytes` sends any path through LFS.
pub(crate) fn has_lfs_filter(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).lines().any(|line| {
        let line = line.trim();
        !line.starts_with('#') && line.split_whitespace().skip(1).any(|t| t == "filter=lfs")
    })
}

fn read_user_name(git: &GitCli, root: &Path) -> Option<String> {
    let (code, stdout, _) = git
        .run_status(root, &["config", "--get", "user.name"], None)
        .ok()?;
    (code == 0)
        .then(|| stdout.trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where git-lfs itself says the store is, for each way `lfs.storage` can name it.
    #[test]
    fn finds_the_store_where_git_lfs_keeps_it() {
        let test = crate::testing::TestRepo::init();
        let elsewhere = tempfile::tempdir().unwrap();
        let absolute = elsewhere.path().to_str().unwrap().replace('\\', "/");
        for storage in [None, Some("../store"), Some("shared/lfs"), Some(&absolute)] {
            if let Some(dir) = storage {
                test.git(&["config", "lfs.storage", dir]);
            }
            let repo = crate::repo::open(test.path()).unwrap();
            let store = repo.lfs_objects();
            fs::create_dir_all(store).unwrap();
            let env = test.git(&["lfs", "env"]);
            let theirs = env
                .lines()
                .find_map(|l| l.strip_prefix("LocalMediaDir="))
                .unwrap();
            assert_eq!(
                store.canonicalize().unwrap(),
                Path::new(theirs).canonicalize().unwrap(),
                "{storage:?}"
            );
            assert!(lfs_object_path(&repo, &"ab".repeat(32)).starts_with(store));
            assert_eq!(repo.lfs_objects(), store);
        }
    }

    #[test]
    fn parses_lfs_locks_json_and_identifies_owner() {
        let raw = r#"[
          {"id":"11","path":"Assets\\Art\\Hero.png","owner":{"name":"Alice"},"locked_at":"2026-01-01T00:00:00Z"},
          {"id":"12","path":"Assets/Audio/Sfx.wav","owner":{"name":"Bob"},"locked_at":"2026-01-02T00:00:00Z"}
        ]"#;
        let locks = parse_locks_json(raw, Some("alice")).unwrap();
        assert_eq!(locks.len(), 2);
        assert_eq!(locks[0].path, "Assets/Art/Hero.png");
        assert!(locks[0].ours);
        assert!(!locks[1].ours);
    }

    #[test]
    fn the_server_says_which_locks_are_ours() {
        let raw = r#"{
          "ours": [{"id":"11","path":"Assets\\Hero.png","owner":{"name":"mdemol-j2"},"locked_at":"2026-01-01T00:00:00Z"}],
          "theirs": [{"id":"12","path":"Assets/Sfx.wav","owner":{"name":"bob"},"locked_at":"2026-01-02T00:00:00Z"}]
        }"#;
        let locks = parse_verified_locks_json(raw).unwrap();
        assert_eq!(locks.len(), 2);
        assert_eq!(
            (locks[0].path.as_str(), locks[0].ours),
            ("Assets/Hero.png", true)
        );
        assert_eq!((locks[1].owner.as_str(), locks[1].ours), ("bob", false));
        assert!(
            parse_verified_locks_json(r#"{"ours":null,"theirs":[]}"#)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn detects_and_parses_lfs_pointer_bytes() {
        let ptr = b"version https://git-lfs.github.com/spec/v1\noid sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789\nsize 4096\n";
        assert!(is_lfs_pointer(ptr));
        assert!(!is_lfs_pointer(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(
            parse_lfs_pointer(ptr),
            Some((
                "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_owned(),
                4096
            ))
        );
        assert_eq!(parse_lfs_pointer(b"\x89PNG\r\n\x1a\n"), None);

        // Pointers committed with CRLF line ends are pointers too.
        let crlf = String::from_utf8_lossy(ptr).replace('\n', "\r\n");
        assert!(is_lfs_pointer(crlf.as_bytes()));
        assert_eq!(parse_lfs_pointer(crlf.as_bytes()), parse_lfs_pointer(ptr));
    }

    #[test]
    fn collects_lfs_cache_dir_and_parses_prune_dry_run() {
        let dir = tempfile::tempdir().unwrap();
        let oid_a = "a".repeat(64);
        let oid_b = "b".repeat(64);
        let subdir = dir.path().join("aa/aa");
        fs::create_dir_all(&subdir).unwrap();
        fs::write(subdir.join(&oid_a), vec![1u8; 1200]).unwrap();
        fs::write(subdir.join(&oid_b), vec![2u8; 800]).unwrap();

        let mut map = HashMap::new();
        collect_lfs_objects(dir.path(), &mut map);
        assert_eq!(map.len(), 2);
        assert_eq!(map[&oid_a], 1200);
        assert_eq!(map[&oid_b], 800);

        let dry_run = format!("prune: 1 local objects, 1 retained, done.\n* {oid_b} (800 B)\n");
        let prunable = parse_lfs_prune_dry_run(&dry_run);
        assert_eq!(prunable, HashSet::from([oid_b]));
        let stats = cache_stats(&map, &prunable);
        assert_eq!((stats.prunable_count, stats.prunable_bytes), (1, 800));
        assert!(parse_lfs_prune_dry_run("prune: 3 local objects, 3 retained, done.").is_empty());
    }

    #[test]
    fn validates_and_detects_hydrated_lfs_objects() {
        let init = crate::testing::TestRepo::init();
        init.write("a.txt", "hi\n").commit_all("init");
        let repo = crate::repo::open(init.path()).unwrap();
        let git = GitCli::new(&crate::git::locate().unwrap());

        let oid = "ab".repeat(32);
        assert!(!lfs_is_hydrated(&repo, &oid));
        assert!(!lfs_is_hydrated(&repo, "not-a-sha256"));

        let err = lfs_fetch_object(&git, &repo, "bad", 10, None).unwrap_err();
        assert!(matches!(err, Error::Refused(_)));

        let err = lfs_fetch_object(&git, &repo, &oid, 10, Some("--skip")).unwrap_err();
        assert!(matches!(err, Error::Refused(_)));

        let obj_path = lfs_object_path(&repo, &oid);
        fs::create_dir_all(obj_path.parent().unwrap()).unwrap();
        fs::write(&obj_path, b"hydrated payload").unwrap();

        assert!(lfs_is_hydrated(&repo, &oid));
        assert!(!lfs_fetch_object(&git, &repo, &oid, 16, Some("Art/tex.png")).unwrap());
    }
}
