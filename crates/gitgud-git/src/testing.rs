use std::cell::Cell;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use crate::repo::{Change, Entry, EntryKind};

const EPOCH: i64 = 1_700_000_000;

/// A throwaway repository in a temp dir, driven by the real `git` CLI.
///
/// Local config pins identity, line endings and signing, so tests don't depend on
/// the machine's global or system git config. Every git call advances a fake
/// clock by a minute, so commit dates are distinct and orders are deterministic.
pub struct TestRepo {
    dir: TempDir,
    clock: Cell<i64>,
}

impl TestRepo {
    /// Creates an empty repository on branch `main`.
    ///
    /// # Panics
    /// When the temp dir or `git init` fails.
    pub fn init() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().expect("create temp dir"),
            clock: Cell::new(EPOCH),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.pin_config();
        repo
    }

    /// `git clone --depth <depth>` of this repository, with all its branches.
    ///
    /// # Panics
    /// When the temp dir or `git clone` fails.
    pub fn shallow_clone(&self, depth: u32) -> Self {
        let clone = Self {
            dir: tempfile::tempdir().expect("create temp dir"),
            clock: Cell::new(self.clock.get()),
        };
        let path = self.path().to_str().expect("temp path is UTF-8");
        clone.git(&[
            "clone",
            "-q",
            "--no-single-branch",
            "--depth",
            &depth.to_string(),
            "-c",
            "core.autocrlf=false",
            &format!("file:///{}", path.replace('\\', "/")),
            ".",
        ]);
        clone.pin_config();
        clone
    }

    fn pin_config(&self) {
        for (key, value) in [
            ("user.name", "gitgud tests"),
            ("user.email", "tests@gitgud.invalid"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
        ] {
            self.git(&["config", key, value]);
        }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Writes `contents` to `rel`, creating parent directories.
    ///
    /// # Panics
    /// On an I/O error.
    pub fn write(&self, rel: &str, contents: &str) -> &Self {
        let path = self.path().join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(path, contents).expect("write file");
        self
    }

    /// Deletes the file at `rel`.
    ///
    /// # Panics
    /// On an I/O error.
    pub fn remove(&self, rel: &str) -> &Self {
        std::fs::remove_file(self.path().join(rel)).expect("remove file");
        self
    }

    /// Runs `git <args>` in the repository and returns stdout.
    ///
    /// # Panics
    /// When git can't start or exits non-zero; the message carries stderr.
    pub fn git(&self, args: &[&str]) -> String {
        let out = self.git_output(args);
        assert!(
            out.status.success(),
            "git {} failed:\n{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("git stdout is UTF-8")
    }

    /// Runs `git <args>` and returns whether it exited zero, for commands that are
    /// expected to fail (a conflicting merge).
    ///
    /// # Panics
    /// When git can't start.
    pub fn git_ok(&self, args: &[&str]) -> bool {
        self.git_output(args).status.success()
    }

    fn git_output(&self, args: &[&str]) -> std::process::Output {
        let now = self.clock.get() + 60;
        self.clock.set(now);
        let date = format!("@{now} +0000");
        Command::new("git")
            .args(["-c", "init.defaultBranch=master"])
            .args(args)
            .current_dir(self.path())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .expect("run git")
    }

    /// Commits reachable from branches, remote branches, tags and HEAD as
    /// `(id, parent ids)`, in `git log --topo-order` order: the oracle for the
    /// gix-based topology.
    ///
    /// # Panics
    /// When git fails.
    pub fn cli_topo(&self) -> Vec<(String, Vec<String>)> {
        self.cli_log("--topo-order")
    }

    /// As [`TestRepo::cli_topo`], in `git log --date-order` order.
    ///
    /// # Panics
    /// When git fails.
    pub fn cli_date(&self) -> Vec<(String, Vec<String>)> {
        self.cli_log("--date-order")
    }

    fn cli_log(&self, order: &str) -> Vec<(String, Vec<String>)> {
        self.git(&[
            "log",
            order,
            "--branches",
            "--remotes",
            "--tags",
            "HEAD",
            "--format=%H %P",
        ])
        .lines()
        .map(|line| {
            let mut ids = line.split_whitespace().map(str::to_owned);
            let id = ids.next().expect("commit id");
            (id, ids.collect())
        })
        .collect()
    }

    /// Stages everything and commits it.
    ///
    /// # Panics
    /// When the commit fails.
    pub fn commit_all(&self, message: &str) -> &Self {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self
    }

    /// The status as `git status --porcelain=v2` reports it, mapped to gitgud's
    /// model and sorted by path: the oracle the gix-based status is checked against.
    ///
    /// # Panics
    /// When git fails or prints a record this parser doesn't know.
    pub fn cli_status(&self) -> Vec<Entry> {
        let out = self.git(&[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ]);
        let mut entries: Vec<Entry> = out
            .split('\0')
            .filter(|r| !r.is_empty())
            .map(parse_porcelain_v2)
            .collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        for chunk in entries.chunks_mut(200) {
            let mut args = vec!["check-attr", "-z", "filter", "--"];
            args.extend(chunk.iter().map(|e| e.path.as_str()));
            let out = self.git(&args);
            let values: Vec<bool> = out
                .split('\0')
                .skip(2)
                .step_by(3)
                .map(|v| v == "lfs")
                .collect();
            for (e, lfs) in chunk.iter_mut().zip(values) {
                e.lfs = lfs;
            }
        }
        entries
    }
}

/// The work-tree file at `path`, or `None` when it isn't there as text.
pub fn read(repo: &TestRepo, path: &str) -> Option<String> {
    std::fs::read_to_string(repo.path().join(path)).ok()
}

/// The full id of revision `what`.
///
/// # Panics
/// When git doesn't know it.
pub fn rev(repo: &TestRepo, what: &str) -> String {
    repo.git(&["rev-parse", what]).trim().to_owned()
}

/// The id HEAD points at.
///
/// # Panics
/// Before the first commit.
pub fn head(repo: &TestRepo) -> String {
    rev(repo, "HEAD")
}

/// The subjects of `range`, newest first.
///
/// # Panics
/// When git doesn't know the range.
pub fn subjects(repo: &TestRepo, range: &str) -> Vec<String> {
    repo.git(&["log", "--format=%s", range])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn parse_porcelain_v2(record: &str) -> Entry {
    let (tag, rest) = record.split_at(1);
    let rest = &rest[1..];
    match tag {
        "?" => Entry {
            path: rest.to_owned(),
            kind: EntryKind::Untracked,
            index: None,
            worktree: None,
            lfs: false,
        },
        "1" => {
            let fields: Vec<&str> = rest.splitn(8, ' ').collect();
            let xy = fields[0].as_bytes();
            Entry {
                path: fields[7].to_owned(),
                kind: EntryKind::Tracked,
                index: change(xy[0]),
                worktree: change(xy[1]),
                lfs: false,
            }
        }
        "u" => {
            let fields: Vec<&str> = rest.splitn(10, ' ').collect();
            Entry {
                path: fields[9].to_owned(),
                kind: EntryKind::Conflicted,
                index: None,
                worktree: None,
                lfs: false,
            }
        }
        _ => panic!("unexpected porcelain v2 record: {record:?}"),
    }
}

fn change(code: u8) -> Option<Change> {
    match code {
        b'.' => None,
        b'A' => Some(Change::Added),
        b'M' => Some(Change::Modified),
        b'D' => Some(Change::Deleted),
        b'T' => Some(Change::TypeChange),
        other => panic!("unexpected porcelain v2 status code {:?}", other as char),
    }
}
