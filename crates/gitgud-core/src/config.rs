use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::git::{GitInfo, GitSource, GitVersion, MIN_GIT_LFS};
use crate::repo::{Error, read_err};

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
    let temp = std::env::temp_dir();
    let lfs_version = git
        .run(&temp, &["lfs", "version"], None)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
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
}
