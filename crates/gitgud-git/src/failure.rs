use serde::{Serialize, Serializer};
use specta::Type;

use crate::repo::Error;
use crate::reversions::Reversion;

/// What kind of error this is, so the UI can explain it or act on it without reading its
/// text. `Other`: its message says it all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Failure {
    Cancelled,
    NotDownloaded,
    NotInVersion,
    NotText,
    LibraryDamaged,
    RemoteAhead,
    PushRejected,
    SignIn,
    SshAccess,
    IndexLocked,
    RefLocked,
    /// Edited `files` a switch would overwrite (not listed when a merge would).
    EditsInTheWay {
        files: Vec<String>,
    },
    /// New `files` a switch would overwrite (not listed when a merge would).
    NewFilesInTheWay {
        files: Vec<String>,
    },
    NoIdentity,
    NotARepo,
    Detached,
    Conflicts,
    NoUpstream,
    Unreachable {
        host: Option<String>,
    },
    NotFullyMerged,
    FileGone,
    UnknownRevision,
    SubmoduleChanged,
    Lfs,
    InProgress,
    NothingStaged,
    /// A commit that would put files back to before `reversions`' commits.
    UndoesCommits {
        reversions: Vec<Reversion>,
    },
    Ownership,
    Other,
}

#[derive(Serialize, Type)]
struct Wire {
    #[serde(flatten)]
    failure: Failure,
    message: String,
}

impl Type for Error {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        Wire::definition(types)
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        Wire {
            failure: self.failure(),
            message: self.to_string(),
        }
        .serialize(s)
    }
}

impl Error {
    #[must_use]
    pub fn failure(&self) -> Failure {
        match self {
            Self::Cancelled => Failure::Cancelled,
            Self::NotDownloaded(_) => Failure::NotDownloaded,
            Self::NotInVersion(_) => Failure::NotInVersion,
            Self::NotText(_) => Failure::NotText,
            Self::NotARepo(_) => Failure::NotARepo,
            Self::UndoesCommits(reversions) => Failure::UndoesCommits {
                reversions: reversions.clone(),
            },
            Self::Stale(_) | Self::UnknownRepo(_) | Self::Bare(_) => Failure::Other,
            Self::Read(_) | Self::Refused(_) | Self::Git(_) | Self::Command { .. } => {
                of_text(&self.to_string())
            }
        }
    }
}

/// Reads git's own words, the only thing that tells its errors apart. The first match wins:
/// git often prints a cause and its consequences together.
fn of_text(message: &str) -> Failure {
    let text = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let follows = |first: &str, then: &str| {
        text.lines()
            .filter_map(|l| l.split_once(first))
            .any(|(_, rest)| rest.contains(then))
    };

    if has(&["corrupt library file"]) {
        Failure::LibraryDamaged
    } else if follows("rejected", "non-fast-forward")
        || has(&[
            "fetch first",
            "updates were rejected because the tip of your current branch is behind",
        ])
    {
        Failure::RemoteAhead
    } else if follows("rejected", "stale info") {
        Failure::PushRejected
    } else if has(&[
        "authentication failed",
        "invalid username or password",
        "could not read username",
        "terminal prompts disabled",
        "403 forbidden",
    ]) {
        Failure::SignIn
    } else if has(&[
        "permission denied (publickey)",
        "host key verification failed",
        "could not read from remote repository",
    ]) {
        Failure::SshAccess
    } else if has(&[
        "could not resolve host",
        "failed to connect",
        "connection timed out",
        "unable to access",
    ]) {
        Failure::Unreachable {
            host: named_host(message, &text),
        }
    } else if has(&["git-lfs", "smudge error", "pointer file error", "lfs:"]) {
        Failure::Lfs
    } else if has(&["failed to push some refs"]) {
        Failure::PushRejected
    } else if follows("index.lock", "exists") || follows("unable to create '", "index.lock'") {
        Failure::IndexLocked
    } else if has(&["cannot lock ref", "unable to update local ref"]) {
        Failure::RefLocked
    } else if has(&["your local changes to the following files would be overwritten"]) {
        Failure::EditsInTheWay {
            files: files_in_the_way(message),
        }
    } else if has(&["untracked working tree files would be overwritten"]) {
        Failure::NewFilesInTheWay {
            files: files_in_the_way(message),
        }
    } else if has(&[
        "author identity unknown",
        "please tell me who you are",
        "empty ident name",
    ]) {
        Failure::NoIdentity
    } else if has(&[
        "not a git repository",
        "does not appear to be a git repository",
    ]) {
        Failure::NotARepo
    } else if has(&["head detached", "not currently on a branch"]) {
        Failure::Detached
    } else if has(&[
        "exiting because of an unresolved conflict",
        "you must resolve all conflicts",
        "needs merge",
        "conflict (",
    ]) {
        Failure::Conflicts
    } else if has(&[
        "there is no tracking information",
        "has no upstream branch",
        "set-upstream",
    ]) {
        Failure::NoUpstream
    } else if has(&["is not fully merged"]) {
        Failure::NotFullyMerged
    } else if follows("pathspec '", "' did not match") {
        Failure::FileGone
    } else if has(&["unknown revision", "bad revision"]) {
        Failure::UnknownRevision
    } else if follows("submodule", "modified") || follows("submodule", "dirty") {
        Failure::SubmoduleChanged
    } else if has(&[
        "already in progress",
        "merge_head exists",
        "cherry_pick_head",
        "rebase_head",
    ]) {
        Failure::InProgress
    } else if has(&["nothing to commit", "no changes added to commit"]) {
        Failure::NothingStaged
    } else if has(&["dubious ownership", "safe.directory"]) {
        Failure::Ownership
    } else {
        Failure::Other
    }
}

/// The files git lists, one per tab-indented line, under "would be overwritten by checkout:".
fn files_in_the_way(message: &str) -> Vec<String> {
    message
        .lines()
        .skip_while(|l| !l.ends_with("would be overwritten by checkout:"))
        .skip(1)
        .map_while(|l| l.strip_prefix('\t'))
        .map(|l| l.trim().to_owned())
        .collect()
}

/// The host git or ssh says it couldn't reach; `text` is `message` in lower case.
fn named_host(message: &str, text: &str) -> Option<String> {
    let at = [
        "could not resolve host",
        "failed to connect to ",
        "connect to host ",
        "://",
    ]
    .iter()
    .filter_map(|w| text.find(w).map(|i| i + w.len()))
    .min()?;
    let rest = &message[at..];
    let rest = rest.strip_prefix("name").unwrap_or(rest);
    let word = rest
        .trim_start_matches([':', ' '])
        .split(['/', ' ', '\'', '\n'])
        .next()?;
    let host = word.rsplit('@').next()?;
    let end = host
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
        .unwrap_or(host.len());
    (end > 0).then(|| host[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(message: &str) -> Failure {
        Error::Command {
            command: "git".into(),
            message: message.into(),
        }
        .failure()
    }

    #[test]
    fn an_error_crosses_as_its_kind_and_its_message() {
        let wire = |e: Error| serde_json::to_value(&e).unwrap();
        assert_eq!(
            wire(Error::Cancelled),
            serde_json::json!({ "kind": "cancelled", "message": "cancelled" })
        );
        let gone = "could not read the repository: pathspec 'a' did not match any file(s)";
        assert_eq!(
            wire(Error::Read("pathspec 'a' did not match any file(s)".into())),
            serde_json::json!({ "kind": "fileGone", "message": gone })
        );
        let blocked = "error: Your local changes to the following files would be overwritten by checkout:\n\ta.cs\nAborting";
        assert_eq!(
            wire(Error::Command {
                command: "git checkout".into(),
                message: blocked.into()
            }),
            serde_json::json!({ "kind": "editsInTheWay", "files": ["a.cs"], "message": blocked })
        );
    }

    #[test]
    fn git_s_words_tell_its_errors_apart() {
        for (message, kind) in [
            (
                "! [rejected] main -> main (non-fast-forward)\nhint: Updates were rejected because the tip of your current branch is behind\nerror: failed to push some refs to 'x'",
                Failure::RemoteAhead,
            ),
            (
                "! [rejected] main -> main (stale info)",
                Failure::PushRejected,
            ),
            (
                "fatal: Authentication failed for 'https://x/'",
                Failure::SignIn,
            ),
            (
                "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                Failure::SshAccess,
            ),
            (
                "fatal: Unable to create 'C:/r/.git/index.lock': File exists.",
                Failure::IndexLocked,
            ),
            (
                "error: cannot lock ref 'refs/heads/a/b'",
                Failure::RefLocked,
            ),
            (
                "fatal: unable to auto-detect email address\nAuthor identity unknown",
                Failure::NoIdentity,
            ),
            (
                "error: the branch 'x' is not fully merged",
                Failure::NotFullyMerged,
            ),
            (
                "error: pathspec 'Assets/Old.prefab' did not match any file(s) known to git",
                Failure::FileGone,
            ),
            ("fatal: bad revision 'feature/x'", Failure::UnknownRevision),
            (
                "Error downloading object: Tex.psd (LFS: smudge error)",
                Failure::Lfs,
            ),
            (
                "nothing to commit, working tree clean",
                Failure::NothingStaged,
            ),
            ("something unexpected happened", Failure::Other),
            (
                "fatal: Authentication failed for 'https://x/'\nerror: failed to push some refs to 'https://x/'",
                Failure::SignIn,
            ),
            (
                "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.\nerror: failed to push some refs to 'origin'",
                Failure::SshAccess,
            ),
            (
                "fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host: github.com\nerror: failed to push some refs to 'origin'",
                Failure::Unreachable {
                    host: Some("github.com".into()),
                },
            ),
            (
                "LFS: upload failed\nerror: failed to push some refs to 'origin'",
                Failure::Lfs,
            ),
            (
                "index.lock exists: another git is working in this repository",
                Failure::IndexLocked,
            ),
        ] {
            assert_eq!(git(message), kind, "{message}");
        }
    }

    #[test]
    fn a_blocked_switch_names_the_files_in_the_way() {
        let edits = "error: Your local changes to the following files would be overwritten by checkout:\n\tAssets/A b.cs\n\tREADME.md\nPlease commit your changes or stash them before you switch branches.\nAborting";
        assert_eq!(
            git(edits),
            Failure::EditsInTheWay {
                files: vec!["Assets/A b.cs".into(), "README.md".into()]
            }
        );
        let added = "error: The following untracked working tree files would be overwritten by checkout:\n\tnew.txt\nPlease move or remove them before you switch branches.\nAborting";
        assert_eq!(
            git(added),
            Failure::NewFilesInTheWay {
                files: vec!["new.txt".into()]
            }
        );
        let merge = "error: Your local changes to the following files would be overwritten by merge:\n\ta.txt\n";
        assert_eq!(git(merge), Failure::EditsInTheWay { files: vec![] });
    }

    #[test]
    fn an_unreachable_remote_is_named() {
        for (message, host) in [
            (
                "fatal: unable to access 'https://max@bitbucket.org/team/boat.git/': Could not resolve host: bitbucket.org",
                Some("bitbucket.org"),
            ),
            (
                "fatal: unable to access 'https://max@git.work.example/boat.git/': The requested URL returned error: 503",
                Some("git.work.example"),
            ),
            (
                "ssh: Could not resolve hostname nowhere.example: Name or service not known",
                Some("nowhere.example"),
            ),
            (
                "ssh: connect to host github.com port 22: Connection timed out",
                Some("github.com"),
            ),
            ("fatal: Connection timed out", None),
        ] {
            assert_eq!(
                git(message),
                Failure::Unreachable {
                    host: host.map(str::to_owned)
                },
                "{message}"
            );
        }
    }
}
