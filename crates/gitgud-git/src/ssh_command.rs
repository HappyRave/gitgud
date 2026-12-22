use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use crate::sync::lock;

type FileStamp = (Option<SystemTime>, u64);

#[derive(Clone, PartialEq, Eq, Hash)]
struct SshCacheKey {
    cwd: PathBuf,
    global_env: Option<OsString>,
    system_env: Option<OsString>,
    home_env: Option<OsString>,
}

struct SshCacheEntry {
    repo_config: PathBuf,
    repo_stamp: Option<FileStamp>,
    global_config: Option<PathBuf>,
    global_stamp: Option<FileStamp>,
    has_ssh_command: bool,
}

static SSH_CMD_CACHE: LazyLock<Mutex<HashMap<SshCacheKey, SshCacheEntry>>> =
    LazyLock::new(Mutex::default);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

fn global_config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("GIT_CONFIG_GLOBAL").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".gitconfig"))
}

/// Whether git's config at `cwd` sets `core.sshCommand`, cached until a config file changes.
pub(crate) fn has_configured_ssh_command(cwd: &Path) -> bool {
    let key = SshCacheKey {
        cwd: cwd.to_path_buf(),
        global_env: std::env::var_os("GIT_CONFIG_GLOBAL"),
        system_env: std::env::var_os("GIT_CONFIG_SYSTEM"),
        home_env: std::env::var_os("HOME"),
    };
    {
        let cache = lock(&SSH_CMD_CACHE);
        if let Some(entry) = cache.get(&key)
            && file_stamp(&entry.repo_config) == entry.repo_stamp
            && entry.global_config.as_deref().and_then(file_stamp) == entry.global_stamp
        {
            return entry.has_ssh_command;
        }
    }

    if let Ok(repo) = gix::discover(cwd) {
        let has_ssh_command = repo
            .config_snapshot()
            .string("core.sshCommand")
            .is_some_and(|s| !s.iter().all(u8::is_ascii_whitespace));
        let repo_config = repo.common_dir().join("config");
        let repo_stamp = file_stamp(&repo_config);
        let global_config = global_config_path();
        let global_stamp = global_config.as_deref().and_then(file_stamp);
        let mut cache = lock(&SSH_CMD_CACHE);
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(
            key,
            SshCacheEntry {
                repo_config,
                repo_stamp,
                global_config,
                global_stamp,
                has_ssh_command,
            },
        );
        return has_ssh_command;
    }
    gix::config::File::from_globals()
        .ok()
        .and_then(|cfg| {
            cfg.string("core.sshCommand")
                .map(|s| !s.iter().all(u8::is_ascii_whitespace))
        })
        .unwrap_or(false)
}
