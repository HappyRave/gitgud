use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize, Serializer};

pub use crate::git_choice::GitChoice;
use crate::process_util::no_console_window;

/// Oldest system git gitgud accepts (spec §2).
pub const MIN_GIT: GitVersion = GitVersion {
    major: 2,
    minor: 45,
    patch: 2,
};

/// Minimum git-lfs version assumed for `--json` lock queries and `GIT_LFS_PROGRESS` (spec §2).
pub const MIN_GIT_LFS: GitVersion = GitVersion {
    major: 3,
    minor: 3,
    patch: 0,
};

/// Where the resolved git binary came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum GitSource {
    #[default]
    System,
    Bundled,
    Custom,
}

/// A git release, compared by major, minor, then patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl GitVersion {
    /// Parses `git --version` output such as `git version 2.56.1.windows.1`.
    ///
    /// # Errors
    /// [`Error::UnparsableVersion`] when the output has no `major.minor` number.
    pub fn parse(output: &str) -> Result<Self, Error> {
        let bad = || Error::UnparsableVersion(output.trim().to_owned());
        let rest = output.trim().strip_prefix("git version ").ok_or_else(bad)?;
        let mut parts = rest.split('.').map(leading_number);
        let major = parts.next().flatten().ok_or_else(bad)?;
        let minor = parts.next().flatten().ok_or_else(bad)?;
        let patch = parts.next().flatten().unwrap_or(0);
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    /// Parses `git lfs version` output such as `git-lfs/3.8.1 (GitHub; windows amd64; ...)`.
    ///
    /// # Errors
    /// [`Error::UnparsableVersion`] when the output has no `major.minor` number.
    pub fn parse_lfs(output: &str) -> Result<Self, Error> {
        let bad = || Error::UnparsableVersion(output.trim().to_owned());
        let trimmed = output.trim();
        let rest = trimmed
            .strip_prefix("git-lfs/")
            .or_else(|| trimmed.strip_prefix("git-lfs "))
            .ok_or_else(bad)?;
        let mut parts = rest.split('.').map(leading_number);
        let major = parts.next().flatten().ok_or_else(bad)?;
        let minor = parts.next().flatten().ok_or_else(bad)?;
        let patch = parts.next().flatten().unwrap_or(0);
        Ok(Self {
            major,
            minor,
            patch,
        })
    }
}

fn leading_number(s: &str) -> Option<u32> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s[..end].parse().ok()
}

impl fmt::Display for GitVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Serialize for GitVersion {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl specta::Type for GitVersion {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        String::definition(types)
    }
}

/// The git executable gitgud runs, its version, and whether it is system or bundled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct GitInfo {
    pub path: PathBuf,
    pub version: GitVersion,
    pub source: GitSource,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("git was not found on PATH")]
    NotFound,
    #[error("could not run {path}: {source}")]
    Spawn {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("unexpected `git --version` output: {0:?}")]
    UnparsableVersion(String),
    #[error("git {found} is too old; gitgud needs {min} or newer")]
    TooOld { found: GitVersion, min: GitVersion },
    #[error("the embedded git is missing from this gitgud install")]
    NoEmbedded,
    #[error("{0} is not a git executable")]
    NotAFile(PathBuf),
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[cfg(windows)]
const GIT_EXE: &str = "git.exe";
#[cfg(not(windows))]
const GIT_EXE: &str = "git";

fn push_unique(out: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !out.contains(&candidate) {
        out.push(candidate);
    }
}

/// Candidate paths for the bundled MinGit executable (installed layout + workspace dev layout).
#[must_use]
pub fn bundled_git_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(raw) = std::env::var_os("GITGUD_BUNDLED_GIT").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_file() {
            push_unique(&mut out, p);
        } else {
            push_unique(&mut out, p.join("cmd").join(GIT_EXE));
            push_unique(&mut out, p.join(GIT_EXE));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        push_unique(
            &mut out,
            exe_dir
                .join("resources")
                .join("git")
                .join("cmd")
                .join(GIT_EXE),
        );
        push_unique(&mut out, exe_dir.join("git").join("cmd").join(GIT_EXE));
        push_unique(
            &mut out,
            exe_dir
                .join("..")
                .join("resources")
                .join("git")
                .join("cmd")
                .join(GIT_EXE),
        );
        let mut cur = Some(exe_dir);
        for _ in 0..6 {
            let Some(dir) = cur else {
                break;
            };
            push_unique(
                &mut out,
                dir.join("src-tauri")
                    .join("resources")
                    .join("git")
                    .join("cmd")
                    .join(GIT_EXE),
            );
            cur = dir.parent();
        }
    }
    #[cfg(debug_assertions)]
    if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
        let root = Path::new(manifest_dir).join("..").join("..");
        push_unique(
            &mut out,
            root.join("src-tauri")
                .join("resources")
                .join("git")
                .join("cmd")
                .join(GIT_EXE),
        );
    }
    out
}

/// Finds the git picked in Settings ([`GitChoice::load`]).
///
/// # Errors
/// See [`locate_choice`].
pub fn locate() -> Result<GitInfo, Error> {
    locate_choice(&GitChoice::load())
}

/// Cached [`locate`]: reuses the previous [`GitInfo`] while [`GitChoice`] is unchanged and its binary still exists.
///
/// # Errors
/// As [`locate`].
pub fn locate_cached() -> Result<GitInfo, Error> {
    use std::sync::{LazyLock, Mutex};
    static CACHE: LazyLock<Mutex<Option<(GitChoice, GitInfo)>>> =
        LazyLock::new(|| Mutex::new(None));
    let choice = GitChoice::load();
    if let Some((cached_choice, info)) = crate::sync::lock(&CACHE).as_ref()
        && *cached_choice == choice
        && info.path.is_file()
    {
        return Ok(info.clone());
    }
    let info = locate_choice(&choice)?;
    *crate::sync::lock(&CACHE) = Some((choice, info.clone()));
    Ok(info)
}

/// Finds the git `choice` names. `Auto` takes `git` on `PATH` and falls back to the embedded
/// MinGit when it is missing or older than [`MIN_GIT`]; the other modes never fall back.
///
/// # Errors
/// The chosen git is missing, can't run, or is older than [`MIN_GIT`].
pub fn locate_choice(choice: &GitChoice) -> Result<GitInfo, Error> {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    match choice {
        GitChoice::Auto => locate_with_fallback(path_var, &bundled_git_candidates()),
        GitChoice::System => locate_in(path_var),
        GitChoice::Embedded => {
            let path = embedded_git().ok_or(Error::NoEmbedded)?;
            checked(path, GitSource::Bundled)
        }
        GitChoice::Custom { path } => {
            if !path.is_file() {
                return Err(Error::NotAFile(path.clone()));
            }
            checked(path.clone(), GitSource::Custom)
        }
    }
}

/// The system git on `PATH`, whatever its version.
#[must_use]
pub fn system_git() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    which::which_in("git", std::env::var_os("PATH"), cwd).ok()
}

/// The embedded MinGit shipped with this install, whatever its version.
#[must_use]
pub fn embedded_git() -> Option<PathBuf> {
    bundled_git_candidates().into_iter().find(|p| p.is_file())
}

fn checked(path: PathBuf, source: GitSource) -> Result<GitInfo, Error> {
    let version = version_of(&path)?;
    if version < MIN_GIT {
        return Err(Error::TooOld {
            found: version,
            min: MIN_GIT,
        });
    }
    Ok(GitInfo {
        path,
        version,
        source,
    })
}

/// Finds `git` on `search_path`, or falls back to the first valid executable in `bundled_candidates`.
///
/// # Errors
/// Returns the system lookup error when neither `search_path` nor `bundled_candidates` provides a
/// git >= [`MIN_GIT`].
pub fn locate_with_fallback(
    search_path: impl AsRef<OsStr>,
    bundled_candidates: &[PathBuf],
) -> Result<GitInfo, Error> {
    match locate_in(search_path) {
        Ok(info) => Ok(info),
        Err(sys_err) => {
            for candidate in bundled_candidates {
                if !candidate.is_file() {
                    continue;
                }
                if let Ok(version) = version_of(candidate)
                    && version >= MIN_GIT
                {
                    return Ok(GitInfo {
                        path: candidate.clone(),
                        version,
                        source: GitSource::Bundled,
                    });
                }
            }
            Err(sys_err)
        }
    }
}

/// Finds `git` on the given search path and checks it against [`MIN_GIT`].
///
/// # Errors
/// [`Error::NotFound`], [`Error::Spawn`], [`Error::UnparsableVersion`] or [`Error::TooOld`].
pub fn locate_in(search_path: impl AsRef<OsStr>) -> Result<GitInfo, Error> {
    let cwd = std::env::current_dir().map_err(|_| Error::NotFound)?;
    let path = which::which_in("git", Some(search_path), cwd).map_err(|_| Error::NotFound)?;
    checked(path, GitSource::System)
}

fn version_of(git: &Path) -> Result<GitVersion, Error> {
    GitVersion::parse(&version_text(git)?)
}

/// `git --version` output, trimmed (`git version 2.56.1.windows.1`).
///
/// # Errors
/// [`Error::Spawn`] or [`Error::UnparsableVersion`] when git fails.
pub fn version_text(git: &Path) -> Result<String, Error> {
    let spawn_err = |source| Error::Spawn {
        path: git.to_owned(),
        source,
    };
    let mut cmd = Command::new(git);
    cmd.arg("--version");
    no_console_window(&mut cmd);
    let out = cmd.output().map_err(spawn_err)?;
    if !out.status.success() {
        return Err(Error::UnparsableVersion(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(major: u32, minor: u32, patch: u32) -> GitVersion {
        GitVersion {
            major,
            minor,
            patch,
        }
    }

    #[test]
    fn parses_plain_version() {
        assert_eq!(
            GitVersion::parse("git version 2.45.2\n").unwrap(),
            v(2, 45, 2)
        );
    }

    #[test]
    fn parses_windows_build() {
        assert_eq!(
            GitVersion::parse("git version 2.56.1.windows.1").unwrap(),
            v(2, 56, 1)
        );
    }

    #[test]
    fn parses_apple_build() {
        assert_eq!(
            GitVersion::parse("git version 2.39.3 (Apple Git-146)").unwrap(),
            v(2, 39, 3)
        );
    }

    #[test]
    fn parses_release_candidate() {
        assert_eq!(
            GitVersion::parse("git version 2.47.0.rc1").unwrap(),
            v(2, 47, 0)
        );
        assert_eq!(
            GitVersion::parse("git version 2.47.0-rc1").unwrap(),
            v(2, 47, 0)
        );
    }

    #[test]
    fn missing_patch_is_zero() {
        assert_eq!(GitVersion::parse("git version 2.50").unwrap(), v(2, 50, 0));
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "hello",
            "git version",
            "git version x.y",
            "git version 2",
        ] {
            assert!(
                matches!(GitVersion::parse(bad), Err(Error::UnparsableVersion(_))),
                "{bad:?} should not parse"
            );
        }
    }

    #[test]
    fn orders_by_component_not_text() {
        assert!(v(2, 45, 10) > v(2, 45, 2));
        assert!(v(2, 100, 0) > v(2, 45, 2));
        assert!(v(3, 0, 0) > v(2, 99, 99));
        assert!(v(2, 45, 1) < MIN_GIT);
        assert!(v(2, 45, 2) >= MIN_GIT);
    }

    #[test]
    fn displays_and_serializes_as_dotted_string() {
        assert_eq!(v(2, 56, 1).to_string(), "2.56.1");
        let too_old = Error::TooOld {
            found: v(2, 30, 0),
            min: MIN_GIT,
        };
        assert_eq!(
            too_old.to_string(),
            "git 2.30.0 is too old; gitgud needs 2.45.2 or newer"
        );
    }
}
