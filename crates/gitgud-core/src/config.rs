use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh64::Xxh64;

use crate::cli::GitCli;
use crate::git::{GitInfo, GitSource, GitVersion, MIN_GIT_LFS};
use crate::remote_url::{HostKind, detect_host};
use crate::repo::{Error, Repo, read_err};

/// Git `user.name` and `user.email` configured at a scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityConfig {
    pub user_name: Option<String>,
    pub user_email: Option<String>,
}

/// Installed tool versions shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDiagnostics {
    pub git_path: String,
    pub git_version: String,
    pub lfs_version: Option<String>,
    pub git_source: GitSource,
    pub lfs_ok: bool,
}

/// Reads `user.name` and `user.email` from global config or from `repo`'s local config.
///
/// # Errors
/// [`Error::Command`] if `git config` fails unexpectedly.
pub fn read_identity(git: &GitCli, repo: Option<&Path>) -> Result<IdentityConfig, Error> {
    if let Some(root) = repo {
        let gix_repo = gix::open(root).map_err(read_err)?;
        let cfg = gix_repo.config_snapshot();
        let get = |key: &str| {
            cfg.string_filter(key, |m| m.source == gix::config::Source::Local)
                .map(|s| s.to_string().trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        return Ok(IdentityConfig {
            user_name: get("user.name"),
            user_email: get("user.email"),
        });
    }
    let temp = std::env::temp_dir();
    let args = [
        "config",
        "--global",
        "--null",
        "--get-regexp",
        r"^user\.(name|email)$",
    ];
    let (code, out, stderr) = git.run_status(&temp, &args, None)?;
    if code == 1 {
        return Ok(IdentityConfig {
            user_name: None,
            user_email: None,
        });
    }
    if code != 0 {
        return Err(crate::cli::command_error(
            &args,
            crate::cli::failure_message("", &stderr),
        ));
    }
    let mut user_name = None;
    let mut user_email = None;
    for entry in out.split('\0').filter(|e| !e.is_empty()) {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        let val = value.trim();
        if val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("user.name") {
            user_name = Some(val.to_owned());
        } else if key.eq_ignore_ascii_case("user.email") {
            user_email = Some(val.to_owned());
        }
    }
    Ok(IdentityConfig {
        user_name,
        user_email,
    })
}

/// Writes or unsets `user.name` and `user.email` in global or local config.
///
/// # Errors
/// [`Error::Command`] if `git config` fails.
pub fn write_identity(
    git: &GitCli,
    repo: Option<&Path>,
    name: &str,
    email: &str,
) -> Result<(), Error> {
    let temp = std::env::temp_dir();
    let cwd = repo.unwrap_or(temp.as_path());
    let scope_flag = if repo.is_some() {
        "--local"
    } else {
        "--global"
    };
    write_config_key(git, cwd, scope_flag, "user.name", name)?;
    write_config_key(git, cwd, scope_flag, "user.email", email)?;
    Ok(())
}

/// Collects installed git and git-lfs version information.
#[must_use]
pub fn tool_diagnostics(git: &GitCli, info: &GitInfo) -> ToolDiagnostics {
    let lfs_version = git.lfs_version().map(str::to_owned);
    let lfs_ok = lfs_version
        .as_deref()
        .and_then(|v| GitVersion::parse_lfs(v).ok())
        .is_some_and(|v| v >= MIN_GIT_LFS);
    ToolDiagnostics {
        git_path: info.path.to_string_lossy().into_owned(),
        git_version: info.version.to_string(),
        lfs_version,
        git_source: info.source,
        lfs_ok,
    }
}

/// Summary of a repository's local `.git/config` and performance settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoConfigHealth {
    pub config_bytes: u64,
    pub stale_lfs_verify_entries: usize,
    pub bitbucket_lfs_host: Option<String>,
    pub bitbucket_access_configured: bool,
    pub many_files_enabled: bool,
    pub fsmonitor_enabled: bool,
    pub untracked_cache_enabled: bool,
    pub index_version: u32,
}

fn parse_stale_lfs_verify_url(line: &[u8]) -> Option<String> {
    let trimmed = line.trim_ascii();
    if !trimmed.starts_with(b"[") || !trimmed.ends_with(b"]") {
        return None;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim_ascii();
    let ws = inner.iter().position(u8::is_ascii_whitespace)?;
    let section = &inner[..ws];
    if !section.eq_ignore_ascii_case(b"lfs") {
        return None;
    }
    let sub = inner[ws..].trim_ascii();
    if sub.len() < 2 || !sub.starts_with(b"\"") || !sub.ends_with(b"\"") {
        return None;
    }
    let url = std::str::from_utf8(&sub[1..sub.len() - 1]).ok()?;
    let lower = url.to_ascii_lowercase();
    (lower.contains("/info/lfs/object/verify?") && lower.contains("upload_id="))
        .then(|| url.to_owned())
}

fn is_section_header(line: &[u8]) -> bool {
    let trimmed = line.trim_ascii();
    trimmed.starts_with(b"[") && trimmed.ends_with(b"]")
}

fn url_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split('/').next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    (!scheme.is_empty() && !host.is_empty()).then(|| format!("{scheme}://{host}"))
}

fn detect_bitbucket_lfs_host(repo: &Repo, stale_url_origin: Option<String>) -> Option<String> {
    if let Some(origin) = stale_url_origin
        && origin.to_ascii_lowercase().contains("bitbucket")
    {
        return Some(origin);
    }
    let gix_repo = repo.gix();
    for name in gix_repo.remote_names() {
        let name = name.to_string();
        if let Some(url) = repo.remote_url(&name)
            && detect_host(&url) == HostKind::Bitbucket
        {
            return Some("https://bitbucket.org".to_owned());
        }
    }
    None
}

fn read_index_version(repo: &Repo) -> u32 {
    let Ok(bytes) = std::fs::read(repo.gix().index_path()) else {
        return 2;
    };
    if bytes.len() >= 8 && &bytes[..4] == b"DIRC" {
        return u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    }
    2
}

/// Hashes `.git/config` while ignoring ephemeral per-upload Bitbucket LFS verify
/// sections (`[lfs ".../info/lfs/object/verify?upload_id=..."]`), so appending
/// those entries does not invalidate in-process `Repo` caches.
#[must_use]
pub(crate) fn config_meaningful_hash(repo: &Repo) -> Option<u64> {
    let bytes = std::fs::read(repo.gix().common_dir().join("config")).ok()?;
    let mut hasher = Xxh64::new(0);
    let mut skip_section = false;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if is_section_header(line) {
            skip_section = parse_stale_lfs_verify_url(line).is_some();
        }
        let trimmed = line.trim_ascii();
        if !skip_section && !trimmed.is_empty() {
            hasher.update(trimmed);
            hasher.update(b"\n");
        }
    }
    Some(hasher.digest())
}

/// Inspects `.git/config` for Bitbucket LFS verify bloat and performance flags.
///
/// # Errors
/// [`Error::Read`] when `.git/config` cannot be read.
pub fn inspect_repo_config_health(repo: &Repo) -> Result<RepoConfigHealth, Error> {
    let config_path = repo.gix().common_dir().join("config");
    let bytes = std::fs::read(&config_path).map_err(read_err)?;
    let config_bytes = bytes.len() as u64;
    let mut stale_lfs_verify_entries = 0usize;
    let mut stale_origin = None;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if let Some(url) = parse_stale_lfs_verify_url(line) {
            stale_lfs_verify_entries += 1;
            if stale_origin.is_none() {
                stale_origin = url_origin(&url);
            }
        }
    }
    let bitbucket_lfs_host = detect_bitbucket_lfs_host(repo, stale_origin);
    let fresh = gix::open(repo.root()).map_err(read_err)?;
    let cfg = fresh.config_snapshot();
    let bitbucket_access_configured = bitbucket_lfs_host.as_deref().is_some_and(|host| {
        cfg.string(&format!("lfs.{host}.access"))
            .is_some_and(|v| !v.to_string().trim().is_empty())
    });
    let many_files_enabled = cfg.boolean("feature.manyFiles").unwrap_or(false);
    let fsmonitor_enabled = cfg.string("core.fsmonitor").is_some_and(|v| {
        let s = v.to_string();
        let t = s.trim();
        !t.is_empty() && !t.eq_ignore_ascii_case("false") && t != "0"
    });
    let untracked_cache_enabled = cfg
        .string("core.untrackedCache")
        .is_some_and(|v| v.to_string().trim().eq_ignore_ascii_case("true"));
    let index_version = read_index_version(repo);

    Ok(RepoConfigHealth {
        config_bytes,
        stale_lfs_verify_entries,
        bitbucket_lfs_host,
        bitbucket_access_configured,
        many_files_enabled,
        fsmonitor_enabled,
        untracked_cache_enabled,
        index_version,
    })
}

struct ConfigLockGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for ConfigLockGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Removes ephemeral Bitbucket `[lfs ".../info/lfs/object/verify?upload_id=..."]`
/// entries from `.git/config` under `config.lock`, and optionally sets
/// `lfs.<host>.access = basic` to prevent git-lfs from appending more.
///
/// # Errors
/// [`Error::Refused`] when `config.lock` already exists, [`Error::Read`] or
/// [`Error::Command`] on I/O or git errors.
pub fn clean_stale_lfs_verify_config(
    repo: &Repo,
    git: &GitCli,
    set_bitbucket_access: bool,
) -> Result<RepoConfigHealth, Error> {
    let common_dir = repo.gix().common_dir().to_owned();
    let config_path = common_dir.join("config");
    let lock_path = common_dir.join("config.lock");
    let mut lock_file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(Error::Refused(
                "git config is currently locked by another process".into(),
            ));
        }
        Err(e) => return Err(read_err(e)),
    };
    let mut guard = ConfigLockGuard {
        path: lock_path.clone(),
        armed: true,
    };

    let bytes = std::fs::read(&config_path).map_err(read_err)?;
    let mut cleaned = Vec::with_capacity(bytes.len());
    let mut skip_section = false;
    let mut stale_origin = None;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if is_section_header(line) {
            if let Some(url) = parse_stale_lfs_verify_url(line) {
                skip_section = true;
                if stale_origin.is_none() {
                    stale_origin = url_origin(&url);
                }
            } else {
                skip_section = false;
            }
        }
        if !skip_section {
            cleaned.extend_from_slice(line);
        }
    }
    lock_file.write_all(&cleaned).map_err(read_err)?;
    lock_file.sync_all().map_err(read_err)?;
    drop(lock_file);
    std::fs::rename(&lock_path, &config_path).map_err(read_err)?;
    guard.armed = false;

    if set_bitbucket_access && let Some(host) = detect_bitbucket_lfs_host(repo, stale_origin) {
        let fresh = gix::open(repo.root()).map_err(read_err)?;
        let already = fresh
            .config_snapshot()
            .string(&format!("lfs.{host}.access"))
            .is_some_and(|v| !v.to_string().trim().is_empty());
        if !already {
            git.run(
                repo.root(),
                &[
                    "config",
                    "--local",
                    "--",
                    &format!("lfs.{host}.access"),
                    "basic",
                ],
                None,
            )?;
        }
    }

    inspect_repo_config_health(repo)
}

/// Unsets every occurrence of `key` in git config, ignoring exit code 5 (key absent).
pub(crate) fn unset_config_key(
    git: &GitCli,
    cwd: &Path,
    scope_flag: Option<&str>,
    key: &str,
) -> Result<(), Error> {
    let mut args = vec!["config"];
    if let Some(flag) = scope_flag {
        args.push(flag);
    }
    args.extend(["--unset-all", "--", key]);
    let (code, stdout, stderr) = git.run_status(cwd, &args, None)?;
    // Exit code 5 means key was already absent.
    if code == 0 || code == 5 {
        Ok(())
    } else {
        Err(crate::cli::command_error(
            &args,
            crate::cli::failure_message(&stdout, &stderr),
        ))
    }
}

fn write_config_key(
    git: &GitCli,
    cwd: &Path,
    scope_flag: &str,
    key: &str,
    value: &str,
) -> Result<(), Error> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        unset_config_key(git, cwd, Some(scope_flag), key)
    } else {
        git.run(cwd, &["config", scope_flag, "--", key, trimmed], None)
            .map(drop)
    }
}

/// Applies or clears local large-repository git optimizations (`feature.manyFiles`
/// + `core.untrackedCache` + index v4, and `core.fsmonitor`).
///
/// # Errors
/// [`Error::Command`] or [`Error::Read`] when updating git config or the index fails.
pub fn optimize_repo_git_config(
    repo: &Repo,
    git: &GitCli,
    many_files: Option<bool>,
    fsmonitor: Option<bool>,
) -> Result<RepoConfigHealth, Error> {
    let root = repo.root();
    if let Some(enable) = many_files {
        if enable {
            git.run(
                root,
                &["config", "--local", "--", "feature.manyFiles", "true"],
                None,
            )?;
            git.run(
                root,
                &["config", "--local", "--", "core.untrackedCache", "true"],
                None,
            )?;
            git.run(
                root,
                &["config", "--local", "--", "index.version", "4"],
                None,
            )?;
            if repo.gix().index_path().is_file() && read_index_version(repo) != 4 {
                git.run(root, &["update-index", "--index-version", "4"], None)?;
            }
        } else {
            unset_config_key(git, root, Some("--local"), "feature.manyFiles")?;
            unset_config_key(git, root, Some("--local"), "core.untrackedCache")?;
            unset_config_key(git, root, Some("--local"), "index.version")?;
            if repo.gix().index_path().is_file() && read_index_version(repo) == 4 {
                git.run(root, &["update-index", "--index-version", "2"], None)?;
            }
        }
    }
    if let Some(enable) = fsmonitor {
        if enable {
            git.run(
                root,
                &["config", "--local", "--", "core.fsmonitor", "true"],
                None,
            )?;
        } else {
            git.run(
                root,
                &["config", "--local", "--", "core.fsmonitor", "false"],
                None,
            )?;
            let _ = git.run_status(root, &["fsmonitor--daemon", "stop"], None);
        }
    }
    inspect_repo_config_health(repo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git;
    use crate::testing::TestRepo;

    #[test]
    fn reads_writes_and_unsets_local_identity() {
        let repo = TestRepo::init();
        let info = git::locate().unwrap();
        let cli = GitCli::new(&info);

        write_identity(&cli, Some(repo.path()), "Max Dev", "max@example.org").unwrap();
        let id = read_identity(&cli, Some(repo.path())).unwrap();
        assert_eq!(
            id,
            IdentityConfig {
                user_name: Some("Max Dev".into()),
                user_email: Some("max@example.org".into()),
            }
        );

        write_identity(&cli, Some(repo.path()), "", "").unwrap();
        let cleared = read_identity(&cli, Some(repo.path())).unwrap();
        assert_eq!(
            cleared,
            IdentityConfig {
                user_name: None,
                user_email: None,
            }
        );

        let diag = tool_diagnostics(&cli, &info);
        assert!(!diag.git_version.is_empty());
    }

    #[test]
    fn meaningful_hash_ignores_stale_bitbucket_lfs_verify_sections() {
        let test = TestRepo::init();
        let repo = crate::repo::open(test.path()).unwrap();
        let before = config_meaningful_hash(&repo).unwrap();

        let cfg_path = test.path().join(".git/config");
        let mut raw = std::fs::read_to_string(&cfg_path).unwrap();
        raw.push_str(
            "\n[lfs \"https://bitbucket.org/org/game.git/info/lfs/object/verify?upload_id=123\"]\n\taccess = basic\n\
             [lfs \"https://bitbucket.org/org/game.git/info/lfs/object/verify?upload_id=456\"]\n\taccess = basic\n",
        );
        std::fs::write(&cfg_path, &raw).unwrap();
        assert_eq!(config_meaningful_hash(&repo).unwrap(), before);

        raw.push_str("\n[user]\n\tname = Changed\n");
        std::fs::write(&cfg_path, &raw).unwrap();
        assert_ne!(config_meaningful_hash(&repo).unwrap(), before);
    }

    #[test]
    fn cleans_stale_lfs_verify_sections_and_sets_bitbucket_access() {
        let test = TestRepo::init();
        test.git(&[
            "remote",
            "add",
            "origin",
            "git@bitbucket.org:team/project.git",
        ]);
        let cfg_path = test.path().join(".git/config");
        let original = std::fs::read_to_string(&cfg_path).unwrap();
        let bloated = format!(
            "{original}\
            # keep this comment\n\
            [lfs \"https://bitbucket.org/team/project.git/info/lfs/object/verify?upload_id=111\"]\n\
            \taccess = basic\n\
            [lfs \"https://bitbucket.org/team/project.git/info/lfs/object/verify?upload_id=222\"]\n\
            \taccess = basic\n\
            [pull]\n\
            \trebase = false\n"
        );
        std::fs::write(&cfg_path, bloated).unwrap();

        let info = git::locate().unwrap();
        let cli = GitCli::new(&info);
        let repo = crate::repo::open(test.path()).unwrap();
        let health = inspect_repo_config_health(&repo).unwrap();
        assert_eq!(health.stale_lfs_verify_entries, 2);
        assert_eq!(
            health.bitbucket_lfs_host.as_deref(),
            Some("https://bitbucket.org")
        );
        assert!(!health.bitbucket_access_configured);

        let after = clean_stale_lfs_verify_config(&repo, &cli, true).unwrap();
        assert_eq!(after.stale_lfs_verify_entries, 0);
        assert!(after.bitbucket_access_configured);
        let cleaned = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(!cleaned.contains("upload_id="));
        assert!(cleaned.contains("# keep this comment"));
        assert!(cleaned.contains("rebase = false"));
        assert_eq!(
            test.git(&["config", "--get", "lfs.https://bitbucket.org.access"])
                .trim(),
            "basic"
        );
    }

    #[test]
    fn clean_config_refuses_when_lock_exists() {
        let test = TestRepo::init();
        let lock = test.path().join(".git/config.lock");
        std::fs::write(&lock, "").unwrap();
        let info = git::locate().unwrap();
        let cli = GitCli::new(&info);
        let repo = crate::repo::open(test.path()).unwrap();
        let err = clean_stale_lfs_verify_config(&repo, &cli, false).unwrap_err();
        assert!(matches!(err, Error::Refused(_)), "{err:?}");
    }

    #[test]
    fn optimize_repo_git_config_toggles_many_files_and_fsmonitor() {
        let test = TestRepo::init();
        test.write("a.txt", "1\n").commit_all("init");
        let info = git::locate().unwrap();
        let cli = GitCli::new(&info);
        let repo = crate::repo::open(test.path()).unwrap();

        let enabled = optimize_repo_git_config(&repo, &cli, Some(true), Some(true)).unwrap();
        assert!(enabled.many_files_enabled);
        assert!(enabled.untracked_cache_enabled);
        assert!(enabled.fsmonitor_enabled);
        assert_eq!(enabled.index_version, 4);

        // Turn both back off so index downgrades to v2 and any fsmonitor daemon stops before TempDir drops.
        let disabled = optimize_repo_git_config(&repo, &cli, Some(false), Some(false)).unwrap();
        assert!(!disabled.many_files_enabled);
        assert!(!disabled.untracked_cache_enabled);
        assert!(!disabled.fsmonitor_enabled);
        assert_eq!(disabled.index_version, 2);
    }
}
