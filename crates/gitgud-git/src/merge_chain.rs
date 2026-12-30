use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::thread::JoinHandle;

use gix::ObjectId;

use crate::cli::{GitCli, command_error};
use crate::git::GitVersion;
use crate::repo::{Error, Repo, parents_of, read_err};

const MERGE_TREE: [&str; 6] = [
    "merge-tree",
    "--write-tree",
    "--name-only",
    "--no-messages",
    "-z",
    "--stdin",
];

/// Older ones hold their answers back until their input ends, so they get one merge each.
const ANSWERS_EACH_LINE: GitVersion = GitVersion {
    major: 2,
    minor: 49,
    patch: 0,
};

/// Replays commits one after another onto a tree, as a rebase would, with one
/// `git merge-tree` for all of them. Writes only objects.
pub(crate) struct MergeChain<'a> {
    repo: &'a Repo,
    git: &'a GitCli,
    tree: ObjectId,
    merger: Option<Merger>,
}

impl<'a> MergeChain<'a> {
    /// # Errors
    /// git's error when `onto` names nothing.
    pub(crate) fn new(repo: &'a Repo, git: &'a GitCli, onto: &str) -> Result<Self, Error> {
        let tree = git.run(
            repo.root(),
            &["rev-parse", &format!("{onto}^{{tree}}")],
            None,
        )?;
        Ok(Self {
            repo,
            git,
            tree: ObjectId::from_hex(tree.trim().as_bytes()).map_err(read_err)?,
            merger: None,
        })
    }

    /// The tree so far, conflicted files with markers.
    pub(crate) fn tree(&self) -> String {
        self.tree.to_string()
    }

    /// Replays `commit` on the tree so far and returns the paths it conflicts on.
    ///
    /// # Errors
    /// [`Error::Read`] when `commit` can't be read, [`Error::Command`] when git can't merge it.
    pub(crate) fn replay(&mut self, commit: &str) -> Result<Vec<String>, Error> {
        let gix = self.repo.gix();
        let id = ObjectId::from_hex(commit.as_bytes()).map_err(read_err)?;
        let tree_of = |id: ObjectId| -> Result<ObjectId, Error> {
            let commit = gix.find_commit(id).map_err(read_err)?;
            Ok(commit.tree_id().map_err(read_err)?.detach())
        };
        let parents = parents_of(&gix, &gix.find_commit(id).map_err(read_err)?)?;
        let (base, base_tree) = match parents.first() {
            Some(&parent) => (parent, tree_of(parent)?),
            None => (
                gix.empty_tree().id().detach(),
                gix.empty_tree().id().detach(),
            ),
        };
        // Still on its own parent: nothing to merge.
        if base_tree == self.tree {
            self.tree = tree_of(id)?;
            return Ok(Vec::new());
        }
        let mut merger = match self.merger.take() {
            Some(merger) => merger,
            None => Merger::start(self.repo, self.git)?,
        };
        let more = self.git.version() >= ANSWERS_EACH_LINE;
        let (tree, conflicts) = merger.merge(base, self.tree, commit, more)?;
        if more {
            self.merger = Some(merger);
        }
        self.tree = tree;
        Ok(conflicts)
    }
}

/// A running `git merge-tree --stdin`.
struct Merger {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr: Option<JoinHandle<String>>,
}

impl Merger {
    fn start(repo: &Repo, git: &GitCli) -> Result<Self, Error> {
        let fail = |e: std::io::Error| command_error(&MERGE_TREE, e.to_string());
        let mut child = git
            .command(repo.root(), &MERGE_TREE)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(fail)?;
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
        let mut err = child.stderr.take().expect("stderr is piped");
        // Read as it comes, so a chatty merge driver can't fill the pipe and hang git.
        let stderr = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = err.read_to_end(&mut text);
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        Ok(Self {
            child,
            stdin,
            stdout,
            stderr: Some(stderr),
        })
    }

    /// The merged tree and the conflicted paths. Without `more`, git ends after this one.
    fn merge(
        &mut self,
        base: ObjectId,
        ours: ObjectId,
        theirs: &str,
        more: bool,
    ) -> Result<(ObjectId, Vec<String>), Error> {
        self.ask(base, ours, theirs, more).map_err(|e| {
            self.stdin = None;
            if self.child.try_wait().ok().flatten().is_none() {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            let said = self.stderr.take().and_then(|reader| reader.join().ok());
            let message = said.filter(|s| !s.is_empty());
            command_error(&MERGE_TREE, message.unwrap_or_else(|| e.to_string()))
        })
    }

    fn ask(
        &mut self,
        base: ObjectId,
        ours: ObjectId,
        theirs: &str,
        more: bool,
    ) -> std::io::Result<(ObjectId, Vec<String>)> {
        let closed = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        let stdin = self.stdin.as_mut().ok_or_else(closed)?;
        stdin.write_all(format!("{base} -- {ours} {theirs}\n").as_bytes())?;
        stdin.flush()?;
        if !more {
            self.stdin = None;
        }
        // `<clean> \0 <tree> \0 (<path> \0)* \0`
        let _clean = self.field()?;
        let tree = ObjectId::from_hex(&self.field()?).map_err(std::io::Error::other)?;
        let mut conflicts = Vec::new();
        loop {
            let path = self.field()?;
            if path.is_empty() {
                return Ok((tree, conflicts));
            }
            conflicts.push(String::from_utf8_lossy(&path).into_owned());
        }
    }

    fn field(&mut self) -> std::io::Result<Vec<u8>> {
        let mut field = Vec::new();
        self.stdout.read_until(0, &mut field)?;
        match field.pop() {
            Some(0) => Ok(field),
            _ => Err(std::io::ErrorKind::UnexpectedEof.into()),
        }
    }
}

impl Drop for Merger {
    fn drop(&mut self) {
        // git ends at the end of its input.
        self.stdin = None;
        let _ = self.child.wait();
        if let Some(reader) = self.stderr.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn chain_on(
        t: &TestRepo,
        onto: &str,
        commits: &[&str],
        version: GitVersion,
    ) -> Vec<(String, Vec<String>)> {
        let mut info = crate::git::locate().unwrap();
        info.version = version;
        let git = GitCli::new(&info);
        let repo = crate::repo::open(t.path()).unwrap();
        let mut chain = MergeChain::new(&repo, &git, onto).unwrap();
        commits
            .iter()
            .map(|c| {
                let id = t.git(&["rev-parse", c]);
                let conflicts = chain.replay(id.trim()).unwrap();
                (chain.tree(), conflicts)
            })
            .collect()
    }

    /// What one `git merge-tree` per commit gives, with the same labels in the markers.
    fn one_by_one(t: &TestRepo, onto: &str, commits: &[&str]) -> Vec<(String, Vec<String>)> {
        let git = GitCli::new(&crate::git::locate().unwrap());
        let mut tree = t.git(&["rev-parse", &format!("{onto}^{{tree}}")]);
        commits
            .iter()
            .map(|c| {
                let id = t.git(&["rev-parse", c]);
                let base = t.git(&["rev-parse", &format!("{c}^^{{tree}}")]);
                let (_, out, _) = git
                    .run_status(
                        t.path(),
                        &[
                            "merge-tree",
                            "--write-tree",
                            "--name-only",
                            "--no-messages",
                            "-z",
                            &format!("--merge-base={}", base.trim()),
                            tree.trim(),
                            id.trim(),
                        ],
                        None,
                    )
                    .unwrap();
                let mut fields = out.split('\0').filter(|f| !f.is_empty()).map(str::to_owned);
                tree = fields.next().unwrap();
                (tree.clone(), fields.collect())
            })
            .collect()
    }

    #[test]
    fn replays_as_one_merge_tree_per_commit_does() {
        let t = TestRepo::init();
        t.write("dir/a b é.txt", "1\n2\n3\n").write("z.txt", "z\n");
        t.commit_all("base");
        t.git(&["checkout", "-q", "-b", "feature"]);
        t.write("dir/a b é.txt", "1\nF\n3\n").write("z.txt", "f\n");
        t.commit_all("both files");
        t.write("new.txt", "n\n").commit_all("clean");
        t.write("z.txt", "g\n").commit_all("again");
        t.git(&["checkout", "-q", "main"]);
        t.write("dir/a b é.txt", "1\nM\n3\n").write("z.txt", "m\n");
        t.commit_all("main moved");

        let commits = ["feature~2", "feature~1", "feature"];
        let chained = chain_on(&t, "main", &commits, ANSWERS_EACH_LINE);

        assert_eq!(chained, one_by_one(&t, "main", &commits));
        assert_eq!(chained, chain_on(&t, "main", &commits, crate::git::MIN_GIT));
        assert_eq!(chained[0].1, ["dir/a b é.txt", "z.txt"]);
        assert!(chained[1].1.is_empty());
        assert_eq!(chained[2].1, ["z.txt"]);
    }

    #[test]
    fn a_merge_git_refuses_says_why() {
        let t = TestRepo::init();
        t.write("a.txt", "a\n").commit_all("base");
        let git = GitCli::new(&crate::git::locate().unwrap());
        let repo = crate::repo::open(t.path()).unwrap();
        let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
        let tree = ObjectId::from_hex(tree.trim().as_bytes()).unwrap();
        let mut merger = Merger::start(&repo, &git).unwrap();

        let err = merger.merge(tree, tree, "nothing-here", true).unwrap_err();
        assert!(err.to_string().contains("nothing-here"), "{err}");
        assert!(merger.merge(tree, tree, "HEAD", true).is_err());
    }
}
