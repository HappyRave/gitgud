use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use crate::cli::GitCli;
use crate::diff::is_binary;
use crate::repo::{Change, EntryKind, Error, Repo, Status, read_err};
use crate::sync::{lock, map_bounded};

/// Untracked text files larger than this aren't counted: an agent's dumps or logs
/// would cost a full read for one number.
const COUNT_MAX: u64 = 4 << 20;
/// How many untracked files are worth counting on several threads.
const THREADS_FROM: usize = 64;
/// Characters of paths per `git diff` call, well under Windows' command-line limit.
const ARGS_CHARS: usize = 20_000;
/// git matches each path it is given against every index entry: past this many, diffing
/// everything is as fast (99,000 files: 1 path 22 ms, 250 paths 140 ms, everything 148 ms).
const MAX_PATHS: usize = 100;
/// `git diff` over the work tree saves a refreshed index otherwise, with no write lock held.
const NO_INDEX_REFRESH: [&str; 2] = ["-c", "diff.autoRefreshIndex=false"];
/// LFS files are left to their tag: diffing them runs git-lfs's clean filter over the whole file.
const NOT_LFS: &str = ":(exclude,attr:filter=lfs)";

/// Lines added and removed in one changed file, as `git diff --numstat --ignore-cr-at-eol` counts them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    /// Binary content: no line counts.
    pub binary: bool,
    /// Only line endings changed (CR / LF): nothing you would see.
    pub eol_only: bool,
}

/// [`FileStat`]s of the working copy per side. LFS files and conflicts are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeStats {
    /// HEAD to index.
    pub staged: Vec<FileStat>,
    /// Index to work tree, untracked files included.
    pub unstaged: Vec<FileStat>,
}

/// The last [`change_stats`] of a repo, so a file that didn't move isn't counted again.
#[derive(Debug, Clone, Default)]
pub(crate) struct Counted {
    rules: Rules,
    staged: Counts,
    unstaged: Counts,
}

/// A file's count with what it was counted from; `None` when git has nothing to show for it.
type Count = (Key, Option<FileStat>);
type Counts = BTreeMap<String, Count>;

/// A file's blob and mode in the index, and its size and time on disk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Key {
    index: Option<(gix::ObjectId, gix::index::entry::Mode)>,
    file: Stamp,
}

/// A file's size and time, `None` when it isn't there.
pub(crate) type Stamp = Option<(u64, Option<SystemTime>)>;

/// What every count depends on: HEAD's tree, and the attributes not committed in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Rules {
    head: Option<gix::ObjectId>,
    attributes: Vec<(PathBuf, Stamp)>,
}

impl Rules {
    pub(crate) fn read(repo: &Repo, status: &Status) -> Result<Self, Error> {
        let gix = repo.gix();
        let attributes = status
            .entries
            .iter()
            .filter(|e| e.path.rsplit('/').next() == Some(".gitattributes"))
            .map(|e| repo.root().join(&e.path))
            .chain([gix.common_dir().join("info/attributes")])
            .map(|p| {
                let stamp = stamp(&p);
                (p, stamp)
            })
            .collect();
        Ok(Self {
            head: Some(gix.head_tree_id_or_empty().map_err(read_err)?.detach()),
            attributes,
        })
    }
}

pub(crate) fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Line counts for every changed file in `status`.
///
/// # Errors
/// Git failures.
pub fn change_stats(git: &GitCli, repo: &Repo, status: &Status) -> Result<ChangeStats, Error> {
    let slot = repo.caches.get_carry::<Counted>(false);
    let saved = || lock(&slot);
    let rules = Rules::read(repo, status)?;
    let index = repo.cached_index()?;
    let mut last = {
        let guard = saved();
        if guard.rules == rules {
            guard.clone()
        } else {
            Counted::default()
        }
    };
    let blob = |path: &str| {
        index
            .entry_by_path(path.into())
            .map(|entry| (entry.id, entry.mode))
    };
    let text = || {
        status
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::Tracked && !e.lfs)
    };
    let staged = text().filter_map(|e| {
        let key = Key {
            index: blob(&e.path),
            file: None,
        };
        Some((e.path.as_str(), e.index?, key))
    });
    let staged = count(git, repo.root(), &["diff", "--cached"], staged, last.staged)?;
    let edited = text().filter_map(|e| {
        let key = Key {
            index: blob(&e.path),
            file: stamp(&repo.root().join(&e.path)),
        };
        Some((e.path.as_str(), e.worktree?, key))
    });
    let new: Vec<(&str, Option<Count>)> = status
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Untracked && !e.lfs)
        .map(|e| (e.path.as_str(), last.unstaged.remove(&e.path)))
        .collect();
    let count_new = |(path, counted): &(&str, Option<Count>)| {
        let key = Key {
            index: None,
            file: stamp(&repo.root().join(path)),
        };
        let stat = match counted {
            Some((k, stat)) if *k == key => stat.clone(),
            _ => untracked_stat(repo.root(), path),
        };
        ((*path).to_owned(), (key, stat))
    };
    // Threads of its own: the shared pools can be busy for minutes.
    let mut new: Counts = if new.len() < THREADS_FROM {
        new.iter().map(count_new).collect()
    } else {
        map_bounded(&new, 6, count_new).into_iter().collect()
    };
    let mut unstaged = count(git, repo.root(), &["diff"], edited, last.unstaged)?;
    unstaged.append(&mut new);
    let list = |counts: &Counts| {
        counts
            .values()
            .filter_map(|(_, stat)| stat.clone())
            .collect()
    };
    let stats = ChangeStats {
        staged: list(&staged),
        unstaged: list(&unstaged),
    };
    *saved() = Counted {
        rules,
        staged,
        unstaged,
    };
    Ok(stats)
}

/// Counts `files` of one side, taking those that didn't move from `last`.
fn count<'a>(
    git: &GitCli,
    root: &Path,
    cmd: &[&str],
    files: impl Iterator<Item = (&'a str, Change, Key)>,
    mut last: Counts,
) -> Result<Counts, Error> {
    let mut counts = Counts::new();
    let mut moved = Vec::new();
    for (path, change, key) in files {
        match last.remove(path) {
            Some((k, stat)) if k == key => {
                counts.insert(path.to_owned(), (k, stat));
            }
            _ => moved.push((path, change, key)),
        }
    }
    if moved.is_empty() {
        return Ok(counts);
    }
    let paths: Vec<&str> = moved.iter().map(|(p, ..)| *p).collect();
    let modified = moved
        .iter()
        .filter(|(_, change, _)| *change == Change::Modified)
        .map(|(p, ..)| *p)
        .collect();
    let mut found: HashMap<String, FileStat> =
        side_stats(git, root, cmd, &[], &modified, Some(&paths))?
            .into_iter()
            .map(|s| (s.path.clone(), s))
            .collect();
    counts.extend(
        moved
            .into_iter()
            .map(|(path, _, key)| (path.to_owned(), (key, found.remove(path)))),
    );
    Ok(counts)
}

/// [`FileStat`]s of commit `id` against its first parent. LFS files are left out.
///
/// # Errors
/// [`Error::Read`] when `id` isn't a commit; git failures.
pub fn commit_stats(git: &GitCli, repo: &Repo, id: &str) -> Result<Vec<FileStat>, Error> {
    let detail = repo.commit_detail(id)?;
    tree_stats(
        git,
        repo.root(),
        detail.parents.first().map(String::as_str),
        &detail.id,
        &modified_in(repo, &detail.files)?,
    )
}

/// [`FileStat`]s of `stash@{index}`, its `-u` untracked files included. LFS files are left out.
///
/// # Errors
/// [`Error::Refused`] when the stash doesn't exist; git failures.
pub fn stash_stats(git: &GitCli, repo: &Repo, index: usize) -> Result<Vec<FileStat>, Error> {
    let detail = repo.stash_detail(index)?;
    let mut stats = tree_stats(
        git,
        repo.root(),
        detail.parents.first().map(String::as_str),
        &detail.id,
        &modified_in(repo, &detail.files)?,
    )?;
    let untracked = repo
        .stash_untracked_parent(&detail.id)?
        .map(|u| tree_stats(git, repo.root(), None, &u, &HashSet::new()))
        .transpose()?
        .unwrap_or_default();
    let seen: HashSet<String> = stats.iter().map(|s| s.path.clone()).collect();
    stats.extend(untracked.into_iter().filter(|s| !seen.contains(&s.path)));
    Ok(stats)
}

/// The modified text files of `files`: LFS files are left out of every numstat, so one
/// asked about would always look missing and cost a second run.
pub(crate) fn modified_in<'f>(
    repo: &Repo,
    files: &'f [crate::diff::FileChange],
) -> Result<HashSet<&'f str>, Error> {
    let modified: Vec<&str> = files
        .iter()
        .filter(|f| f.change == Change::Modified)
        .map(|f| f.path.as_str())
        .collect();
    let lfs = repo.lfs_paths(&modified)?;
    Ok(modified.into_iter().filter(|p| !lfs.contains(*p)).collect())
}

/// `from` → `to` (commits); `None` diffs `to` against nothing, as for a root commit.
fn tree_stats(
    git: &GitCli,
    root: &Path,
    from: Option<&str>,
    to: &str,
    modified: &HashSet<&str>,
) -> Result<Vec<FileStat>, Error> {
    let revs = match from {
        Some(from) => vec![from, to],
        None => vec!["--root", to],
    };
    side_stats(
        git,
        root,
        &["diff-tree", "-r", "--no-commit-id"],
        &revs,
        modified,
        None,
    )
}

/// One side's numstat ignoring CR at line ends. A modified text file missing from it changed
/// only line endings, or nothing git would show (a mode change): the plain numstat of just those
/// files tells which. `cmd` is the diff command, `revs` what it compares, `only` the files
/// asked about: the answer may hold others.
pub(crate) fn side_stats(
    git: &GitCli,
    root: &Path,
    cmd: &[&str],
    revs: &[&str],
    modified: &HashSet<&str>,
    only: Option<&[&str]>,
) -> Result<Vec<FileStat>, Error> {
    let cmd = [&NO_INDEX_REFRESH, cmd].concat();
    let mut args = cmd.clone();
    args.extend([
        "--numstat",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--ignore-cr-at-eol",
    ]);
    args.extend(revs);
    args.extend(["--", NOT_LFS]);
    let asked = only.map_or_else(|| vec![".".to_owned()], specs);
    args.extend(asked.iter().map(String::as_str));
    let mut stats = parse_numstat(&git.run_bytes(root, &args, None)?);
    let seen: HashSet<&str> = stats.iter().map(|s| s.path.as_str()).collect();
    let mut missing: Vec<&str> = modified
        .iter()
        .copied()
        .filter(|p| !seen.contains(p))
        .collect();
    if missing.is_empty() {
        return Ok(stats);
    }
    missing.sort_unstable();
    let mut args = cmd;
    args.extend(["--numstat", "-z", "--no-renames", "--no-ext-diff"]);
    args.extend(revs);
    args.extend(["--", NOT_LFS]);
    let asked = specs(&missing);
    args.extend(asked.iter().map(String::as_str));
    let missing: HashSet<&str> = missing.into_iter().collect();
    let eol = parse_numstat(&git.run_bytes(root, &args, None)?);
    stats.extend(
        eol.into_iter()
            .filter(|s| !s.binary && s.added + s.removed > 0 && missing.contains(s.path.as_str()))
            .map(|s| FileStat {
                eol_only: true,
                ..s
            }),
    );
    Ok(stats)
}

/// Pathspecs for `paths`, or for everything when they are too many.
fn specs(paths: &[&str]) -> Vec<String> {
    // Quotes, a space and the ":(literal)" prefix around each path.
    let chars: usize = paths.iter().map(|p| p.len() + 13).sum();
    if paths.len() > MAX_PATHS || chars > ARGS_CHARS {
        return vec![".".to_owned()];
    }
    paths.iter().map(|p| format!(":(literal){p}")).collect()
}

/// `added \t removed \t path \0` records (`-` counts for binary files), as `--numstat -z --no-renames` prints them.
fn parse_numstat(out: &[u8]) -> Vec<FileStat> {
    out.split(|&b| b == 0)
        .filter_map(|rec| {
            let rec = String::from_utf8_lossy(rec);
            let mut parts = rec.trim_start_matches('\n').splitn(3, '\t');
            let (a, r, path) = (parts.next()?, parts.next()?, parts.next()?);
            if path.is_empty() {
                return None;
            }
            let binary = a == "-";
            Some(FileStat {
                path: path.to_owned(),
                added: a.parse().unwrap_or(0),
                removed: r.parse().unwrap_or(0),
                binary,
                eol_only: false,
            })
        })
        .collect()
}

/// A new file's lines, sniffing for binary content before reading it whole.
pub(crate) fn untracked_stat(root: &Path, path: &str) -> Option<FileStat> {
    let mut file = std::fs::File::open(root.join(path)).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = Vec::new();
    (&mut file).take(8000).read_to_end(&mut head).ok()?;
    let stat = |added, binary| FileStat {
        path: path.to_owned(),
        added,
        removed: 0,
        binary,
        eol_only: false,
    };
    if is_binary(&head) {
        return Some(stat(0, true));
    }
    if len > COUNT_MAX {
        return None;
    }
    let mut all = head;
    file.read_to_end(&mut all).ok()?;
    let newlines = memchr::memchr_iter(b'\n', &all).count();
    let last = usize::from(all.last().is_some_and(|&b| b != b'\n'));
    Some(stat(
        u32::try_from(newlines + last).unwrap_or(u32::MAX),
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn stats(t: &TestRepo) -> ChangeStats {
        let git = GitCli::new(&crate::git::locate().unwrap());
        let repo = crate::repo::open(t.path()).unwrap();
        let status = repo.status().unwrap();
        change_stats(&git, &repo, &status).unwrap()
    }

    fn get<'a>(list: &'a [FileStat], path: &str) -> &'a FileStat {
        list.iter()
            .find(|s| s.path == path)
            .unwrap_or_else(|| panic!("{path} missing from {list:?}"))
    }

    #[test]
    fn counts_lines_per_side_and_flags_line_ending_only_changes() {
        let t = TestRepo::init();
        t.write("code.cs", "a\nb\nc\n")
            .write("eol.shader", "x\ny\n")
            .write("dir/gone.txt", "1\n2\n");
        t.commit_all("init");
        t.write("code.cs", "a\nB\nc\nd\n")
            .write("eol.shader", "x\r\ny\r\n")
            .remove("dir/gone.txt");
        t.write("new.md", "one\ntwo\nthree");
        t.git(&["add", "code.cs"]);
        t.write("code.cs", "a\nB\nc\nd\ne\n");

        let s = stats(&t);
        let staged = get(&s.staged, "code.cs");
        assert_eq!(
            (staged.added, staged.removed, staged.eol_only),
            (2, 1, false)
        );
        let unstaged = get(&s.unstaged, "code.cs");
        assert_eq!((unstaged.added, unstaged.removed), (1, 0));
        let eol = get(&s.unstaged, "eol.shader");
        assert!(eol.eol_only, "{eol:?}");
        assert_eq!((eol.added, eol.removed), (2, 2));
        assert_eq!(get(&s.unstaged, "dir/gone.txt").removed, 2);
        let new = get(&s.unstaged, "new.md");
        assert_eq!((new.added, new.binary), (3, false));
    }

    /// Counting runs while another git may write: saving the index would collide with it.
    #[test]
    fn counting_never_writes_the_index() {
        let t = TestRepo::init();
        t.write("touched.txt", "same\n").write("code.cs", "a\n");
        t.commit_all("init");
        t.write("code.cs", "a\nb\n");
        std::fs::File::options()
            .write(true)
            .open(t.path().join("touched.txt"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
            .unwrap();
        let index = t.path().join(".git/index");
        let before = std::fs::read(&index).unwrap();

        let s = stats(&t);

        assert!(
            std::fs::read(&index).unwrap() == before,
            "the index was rewritten"
        );
        let paths: Vec<&str> = s.unstaged.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["code.cs"]);
    }

    #[test]
    fn binary_files_have_no_counts_and_lfs_files_are_left_out() {
        let t = TestRepo::init();
        t.write(
            ".gitattributes",
            "*.psd filter=lfs diff=lfs merge=lfs -text\n",
        );
        t.write("art.psd", "v1").write("blob.bin", "a\0b");
        t.commit_all("init");
        t.write("art.psd", "v2")
            .write("blob.bin", "a\0c")
            .write("new.bin", "\0\0");

        let s = stats(&t);
        assert!(
            s.unstaged.iter().all(|f| f.path != "art.psd"),
            "{:?}",
            s.unstaged
        );
        assert!(get(&s.unstaged, "blob.bin").binary);
        assert!(get(&s.unstaged, "new.bin").binary);
    }

    #[test]
    fn an_lfs_file_is_never_asked_about_again_as_missing() {
        let t = TestRepo::init();
        t.write(
            ".gitattributes",
            "*.psd filter=lfs diff=lfs merge=lfs -text\n",
        );
        t.commit_all("attributes");
        let (_, repo) = git_repo(&t);
        let change = |path: &str, change| crate::diff::FileChange {
            path: path.into(),
            change,
        };
        let files = [
            change("art.psd", Change::Modified),
            change("code.cs", Change::Modified),
            change("new.cs", Change::Added),
        ];
        assert_eq!(
            modified_in(&repo, &files).unwrap(),
            HashSet::from(["code.cs"])
        );
    }

    fn git_repo(t: &TestRepo) -> (GitCli, Repo) {
        let git = GitCli::new(&crate::git::locate().unwrap());
        (git, crate::repo::open(t.path()).unwrap())
    }

    #[test]
    fn counts_a_commit_against_its_first_parent_and_a_root_commit_against_nothing() {
        let t = TestRepo::init();
        t.write("code.cs", "a\nb\n")
            .write("eol.shader", "x\ny\n")
            .write("gone.txt", "1\n2\n")
            .write(
                ".gitattributes",
                "*.psd filter=lfs diff=lfs merge=lfs -text\n",
            )
            .write("art.psd", "v1");
        t.commit_all("init");
        let root = t.git(&["rev-parse", "HEAD"]).trim().to_owned();
        t.write("code.cs", "a\nB\nc\n")
            .write("eol.shader", "x\r\ny\r\n")
            .write("art.psd", "v2")
            .remove("gone.txt");
        t.commit_all("change");
        let head = t.git(&["rev-parse", "HEAD"]).trim().to_owned();
        let (git, repo) = git_repo(&t);

        let s = commit_stats(&git, &repo, &head).unwrap();
        let code = get(&s, "code.cs");
        assert_eq!((code.added, code.removed, code.eol_only), (2, 1, false));
        assert!(get(&s, "eol.shader").eol_only);
        assert_eq!(get(&s, "gone.txt").removed, 2);
        assert!(s.iter().all(|f| f.path != "art.psd"), "{s:?}");

        let first = commit_stats(&git, &repo, &root).unwrap();
        assert_eq!(get(&first, "code.cs").added, 2);
    }

    #[test]
    fn counts_many_new_files_while_the_shared_pool_is_busy() {
        let t = TestRepo::init();
        for i in 0..THREADS_FROM {
            t.write(&format!("new{i}.txt"), &"line\n".repeat(i));
        }
        let (free, busy) = std::sync::mpsc::channel::<()>();
        let busy = std::sync::Arc::new(std::sync::Mutex::new(busy));
        let pool = crate::sync::io_pool();
        for _ in 0..pool.current_num_threads() {
            let busy = busy.clone();
            pool.spawn(move || {
                let _ = lock(&busy).recv();
            });
        }
        let counted = stats(&t).unstaged;
        drop(free);
        assert_eq!(counted.len(), THREADS_FROM);
        for i in 0..THREADS_FROM {
            assert_eq!(get(&counted, &format!("new{i}.txt")).added, i as u32);
        }
    }

    #[test]
    fn counts_a_stash_with_its_untracked_files() {
        let t = TestRepo::init();
        t.write("a.txt", "1\n").commit_all("init");
        t.write("a.txt", "1\n2\n").write("new.md", "x\ny\nz\n");
        t.git(&["stash", "push", "-u"]);
        let (git, repo) = git_repo(&t);

        let s = stash_stats(&git, &repo, 0).unwrap();
        assert_eq!(get(&s, "a.txt").added, 1);
        assert_eq!(get(&s, "new.md").added, 3);
    }

    #[test]
    fn nothing_changed_runs_no_git() {
        let t = TestRepo::init();
        t.write("a.txt", "a\n").commit_all("init");
        assert_eq!(stats(&t), ChangeStats::default());
    }

    /// The counts now, and the git commands it took to get them.
    fn counted(git: &GitCli, repo: &Repo) -> (ChangeStats, Vec<String>) {
        use crate::jobs::{JobKind, JobSpec, Jobs, LogKind, enter};
        let status = repo.status().unwrap();
        let jobs = Jobs::default();
        let job = jobs.start(JobSpec::new(JobKind::Write, "count"));
        let stats = {
            let _current = enter(job.handle());
            change_stats(git, repo, &status).unwrap()
        };
        let log = jobs.detail(job.id()).unwrap().log;
        let commands = log
            .into_iter()
            .filter(|l| l.kind == LogKind::Command)
            .map(|l| l.text)
            .collect();
        (stats, commands)
    }

    #[test]
    fn only_files_that_changed_since_the_last_count_are_counted() {
        let t = TestRepo::init();
        t.write("a.txt", "1\n").write("b.txt", "1\n");
        t.commit_all("init");
        t.write("a.txt", "1\n2\n").write("b.txt", "1\n2\n");
        let (git, repo) = git_repo(&t);

        let (_, first) = counted(&git, &repo);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].ends_with(":(literal)a.txt :(literal)b.txt"));

        let (same, none) = counted(&git, &repo);
        assert!(none.is_empty(), "{none:?}");
        assert_eq!(get(&same.unstaged, "a.txt").added, 1);

        t.write("b.txt", "1\n2\n3\n");
        let (edited, one) = counted(&git, &repo);
        assert_eq!(one.len(), 1, "{one:?}");
        assert!(!one[0].contains("a.txt"), "{one:?}");
        assert_eq!(get(&edited.unstaged, "a.txt").added, 1);
        assert_eq!(get(&edited.unstaged, "b.txt").added, 2);
    }

    #[test]
    fn staging_a_moved_head_and_new_attributes_count_again() {
        let t = TestRepo::init();
        t.write("a.txt", "1\n").commit_all("one");
        t.write("a.txt", "1\n2\n").commit_all("two");
        t.write("a.txt", "1\n2\n3\n");
        let (git, repo) = git_repo(&t);
        counted(&git, &repo);

        t.git(&["add", "a.txt"]);
        t.write("a.txt", "1\n2\n3\n4\n5\n");
        let (both, _) = counted(&git, &repo);
        assert_eq!(get(&both.staged, "a.txt").added, 1);
        assert_eq!(get(&both.unstaged, "a.txt").added, 2);

        t.git(&["reset", "-q", "--soft", "HEAD^"]);
        let (moved, _) = counted(&git, &repo);
        assert_eq!(get(&moved.staged, "a.txt").added, 2);

        t.write(".gitattributes", "a.txt -diff\n");
        let (binary, _) = counted(&git, &repo);
        assert!(get(&binary.unstaged, "a.txt").binary);
        assert!(get(&binary.staged, "a.txt").binary);
    }

    /// git matches every path it is given against the whole index, so a long list is slower
    /// than no list.
    #[test]
    fn a_long_list_of_files_is_counted_in_one_run() {
        let t = TestRepo::init();
        let names: Vec<String> = (0..=MAX_PATHS).map(|i| format!("f{i}.txt")).collect();
        for n in &names {
            t.write(n, "1\n");
        }
        t.write("eol.txt", "x\ny\n").commit_all("init");
        for n in &names {
            t.write(n, "1\n2\n");
        }
        t.write("eol.txt", "x\r\ny\r\n");
        let (git, repo) = git_repo(&t);

        let (s, commands) = counted(&git, &repo);
        assert_eq!(s.unstaged.len(), names.len() + 1);
        assert!(s.unstaged.iter().all(|f| f.added >= 1));
        assert!(get(&s.unstaged, "eol.txt").eol_only);
        assert_eq!(commands.len(), 2, "{}", commands.len());
        assert!(!commands[0].contains("f1.txt"));
    }

    #[test]
    fn numstat_records_parse_with_spaces_and_binary_dashes() {
        let parsed = parse_numstat(b"3\t1\tsome dir/a b.cs\0-\t-\tart.png\0");
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            (parsed[0].path.as_str(), parsed[0].added, parsed[0].removed),
            ("some dir/a b.cs", 3, 1)
        );
        assert!(parsed[1].binary);
    }

    #[test]
    fn paths_past_the_command_line_limit_ask_about_everything() {
        let long = "x".repeat(9_000);
        assert_eq!(specs(&["a b.cs"]), [":(literal)a b.cs"]);
        assert_eq!(specs(&[long.as_str(); 2]).len(), 2);
        assert_eq!(specs(&[long.as_str(); 3]), ["."]);
    }
}
