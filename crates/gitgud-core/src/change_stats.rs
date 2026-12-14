use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::cli::GitCli;
use crate::diff::is_binary;
use crate::repo::{Change, EntryKind, Error, Repo, Status};

/// Untracked text files larger than this aren't counted: an agent's dumps or logs
/// would cost a full read for one number.
const COUNT_MAX: u64 = 4 << 20;
/// Paths per `git diff` call when checking candidates, well under Windows' command-line limit.
const ARGS_CHARS: usize = 20_000;
/// LFS files are left to their tag: diffing them runs git-lfs's clean filter over the whole file.
const NOT_LFS: &str = ":(exclude,attr:filter=lfs)";

/// Lines added and removed in one changed file, as `git diff --numstat --ignore-cr-at-eol` counts them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeStats {
    /// HEAD to index.
    pub staged: Vec<FileStat>,
    /// Index to work tree, untracked files included.
    pub unstaged: Vec<FileStat>,
}

/// Line counts for every changed file in `status`.
///
/// # Errors
/// Git failures.
pub fn change_stats(git: &GitCli, repo: &Repo, status: &Status) -> Result<ChangeStats, Error> {
    let modified = |side: fn(&crate::repo::Entry) -> Option<Change>| -> HashSet<&str> {
        status
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::Tracked && side(e) == Some(Change::Modified))
            .map(|e| e.path.as_str())
            .collect()
    };
    let mut staged = Vec::new();
    if status.entries.iter().any(|e| e.index.is_some()) {
        staged = side_stats(
            git,
            repo.root(),
            &["diff", "--cached"],
            &[],
            &modified(|e| e.index),
        )?;
    }
    let mut unstaged = Vec::new();
    if status.entries.iter().any(|e| e.worktree.is_some()) {
        unstaged = side_stats(git, repo.root(), &["diff"], &[], &modified(|e| e.worktree))?;
    }
    for e in status
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::Untracked)
    {
        if let Some(stat) = untracked_stat(repo.root(), &e.path) {
            unstaged.push(stat);
        }
    }
    Ok(ChangeStats { staged, unstaged })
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
        &modified_in(&detail.files),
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
        &modified_in(&detail.files),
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

pub(crate) fn modified_in(files: &[crate::diff::FileChange]) -> HashSet<&str> {
    files
        .iter()
        .filter(|f| f.change == Change::Modified)
        .map(|f| f.path.as_str())
        .collect()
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
    )
}

/// One side's numstat ignoring CR at line ends. A modified text file missing from it changed
/// only line endings, or nothing git would show (a mode change): the plain numstat of just those
/// files tells which. `cmd` is the diff command, `revs` what it compares.
pub(crate) fn side_stats(
    git: &GitCli,
    root: &Path,
    cmd: &[&str],
    revs: &[&str],
    modified: &HashSet<&str>,
) -> Result<Vec<FileStat>, Error> {
    let mut args = cmd.to_vec();
    args.extend([
        "--numstat",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--ignore-cr-at-eol",
    ]);
    args.extend(revs);
    args.extend(["--", ".", NOT_LFS]);
    let mut stats = parse_numstat(&git.run_bytes(root, &args, None)?);
    let seen: HashSet<&str> = stats.iter().map(|s| s.path.as_str()).collect();
    let mut missing: Vec<&str> = modified
        .iter()
        .copied()
        .filter(|p| !seen.contains(p))
        .collect();
    missing.sort_unstable();
    let mut eol = Vec::new();
    for chunk in chunks(&missing) {
        let specs: Vec<String> = chunk.iter().map(|p| format!(":(literal){p}")).collect();
        let mut args = cmd.to_vec();
        args.extend(["--numstat", "-z", "--no-renames", "--no-ext-diff"]);
        args.extend(revs);
        args.extend(["--", NOT_LFS]);
        args.extend(specs.iter().map(String::as_str));
        eol.extend(parse_numstat(&git.run_bytes(root, &args, None)?));
    }
    stats.extend(
        eol.into_iter()
            .filter(|s| !s.binary && s.added + s.removed > 0)
            .map(|s| FileStat {
                eol_only: true,
                ..s
            }),
    );
    Ok(stats)
}

fn chunks<'a>(paths: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut out: Vec<Vec<&str>> = Vec::new();
    let mut len = ARGS_CHARS;
    for p in paths {
        // Quotes, a space and the ":(literal)" prefix around each path.
        let cost = p.len() + 13;
        if len + cost > ARGS_CHARS {
            out.push(Vec::new());
            len = 0;
        }
        len += cost;
        out.last_mut().expect("pushed above").push(p);
    }
    out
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
    fn candidate_paths_split_under_the_command_line_limit() {
        let long = "x".repeat(9_000);
        let paths = [long.as_str(), long.as_str(), long.as_str()];
        let c = chunks(&paths);
        assert_eq!(c.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
    }
}
