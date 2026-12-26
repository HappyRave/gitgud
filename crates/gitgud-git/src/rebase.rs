use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::branches::reject_option_like;
use crate::cli::{GitCli, command_error, failure_message};
use crate::conflicts::{Conflict, mark_resolved};
use crate::merge_chain::MergeChain;
use crate::repo::{Error, Repo, read_err, short_oid};

/// git drops a message's lines that start with its comment string, `#` unless told
/// otherwise: one nobody writes keeps `#42 ...` in the messages gitgud prepared.
const COMMENT_STRING: &str = "core.commentString=#gitgud-comment#";

/// git's exit code for a command it refused; a rebase that stops at a commit exits with 1.
const FATAL: i32 = 128;

/// What rebasing the current branch onto another would do, worked out with
/// `git merge-tree` step by step, without touching anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct RebasePlan {
    /// Commits that would be replayed, oldest first.
    pub commits: usize,
    /// Commits on the target the branch doesn't have yet.
    pub behind: usize,
    /// The first step that would stop on conflicts.
    pub conflict: Option<StepConflict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StepConflict {
    /// 1-based.
    pub step: usize,
    pub short_id: String,
    pub subject: String,
    pub paths: Vec<String>,
}

/// A rebase stopped on conflicts (R1 state 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct RebaseState {
    /// The branch being rebased, short name.
    pub branch: String,
    /// What it's rebased onto: the name gitgud was given, else a short id.
    pub onto: String,
    /// 1-based step being applied, of `total`.
    pub step: usize,
    pub total: usize,
    /// Subject of the commit being applied.
    pub subject: String,
    pub conflicts: Vec<Conflict>,
    /// Stopped by an Edit step of a history plan: Continue amends the commit
    /// with what is staged.
    pub editing: bool,
}

/// The banner's three ways forward (R1 state 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RebaseStep {
    Continue,
    Skip,
    Abort,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RebaseOutcome {
    Done,
    Stopped,
}

/// What gitgud remembers about a rebase it runs: `.git/gitgud/rebase.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Started {
    onto_oid: String,
    onto: String,
    /// The step `conflicts` belongs to.
    step: usize,
    conflicts: Vec<Conflict>,
}

impl Repo {
    /// Replays the commits `git rebase onto` would, with `merge-tree`, and reports
    /// the first conflicting step.
    ///
    /// # Errors
    /// [`Error::Command`] for an unknown `onto`.
    pub fn predict_rebase(&self, git: &GitCli, onto: &str) -> Result<RebasePlan, Error> {
        let onto = reject_option_like(onto, "onto")?;
        let root = self.root();
        let range = format!("{onto}...HEAD");
        let commits: Vec<String> = git
            .run(
                root,
                &[
                    "rev-list",
                    "--reverse",
                    "--no-merges",
                    "--cherry-pick",
                    "--right-only",
                    &range,
                    "--",
                ],
                None,
            )?
            .lines()
            .map(str::to_owned)
            .collect();
        let behind_range = format!("HEAD..{onto}");
        let behind: usize = git
            .run(root, &["rev-list", "--count", &behind_range, "--"], None)?
            .trim()
            .parse()
            .map_err(read_err)?;
        let mut chain = MergeChain::new(self, git, onto)?;
        for (i, commit) in commits.iter().enumerate() {
            let paths = chain.replay(commit)?;
            if paths.is_empty() {
                continue;
            }
            let subject = git.run(root, &["log", "-1", "--format=%s", commit, "--"], None)?;
            return Ok(RebasePlan {
                commits: commits.len(),
                behind,
                conflict: Some(StepConflict {
                    step: i + 1,
                    short_id: short_oid(commit),
                    subject: subject.trim().to_owned(),
                    paths,
                }),
            });
        }
        Ok(RebasePlan {
            commits: commits.len(),
            behind,
            conflict: None,
        })
    }

    /// Files a rebase onto `onto` can rewrite: what either side changed since
    /// they split. The op log snapshots exactly these.
    ///
    /// # Errors
    /// [`Error::Command`] for an unknown `onto`.
    pub fn rebase_paths(&self, git: &GitCli, onto: &str) -> Result<Vec<String>, Error> {
        let onto = reject_option_like(onto, "onto")?;
        self.paths_between(git, "HEAD", onto)
    }

    /// As [`Repo::rebase_paths`], for the rebase in progress.
    ///
    /// # Errors
    /// [`Error::Refused`] when no rebase is in progress.
    pub fn rebase_paths_in_progress(&self, git: &GitCli) -> Result<Vec<String>, Error> {
        let orig = self.rebase_file("orig-head")?;
        let onto = self.rebase_file("onto")?;
        self.paths_between(git, &orig, &onto)
    }

    pub(crate) fn paths_between(
        &self,
        git: &GitCli,
        a: &str,
        b: &str,
    ) -> Result<Vec<String>, Error> {
        let a = reject_option_like(a, "revision")?;
        let b = reject_option_like(b, "revision")?;
        let mut paths = Vec::new();
        for range in [format!("{a}...{b}"), format!("{b}...{a}")] {
            let out = git.run(
                self.root(),
                &["diff", "--name-only", "--no-renames", "-z", &range, "--"],
                None,
            )?;
            paths.extend(out.split('\0').filter(|p| !p.is_empty()).map(str::to_owned));
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Rebases the current branch onto `onto`. Stops on the first conflict.
    ///
    /// # Errors
    /// [`Error::Refused`] while a merge or rebase is in progress; git's error
    /// otherwise (local changes in the way...).
    pub fn rebase(&self, git: &GitCli, onto: &str) -> Result<RebaseOutcome, Error> {
        self.ensure_idle()?;
        let onto = reject_option_like(onto, "onto")?;
        let onto_oid = self.resolve_commit(git, onto)?;
        self.run_rebase(
            git,
            &["rebase", "--no-autostash", onto],
            Some((onto, &onto_oid)),
            None,
        )
    }

    /// Continues the rebase in progress once every conflict is staged.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are still conflicted; git's error (an empty
    /// commit asks for Skip).
    pub fn rebase_continue(&self, git: &GitCli) -> Result<RebaseOutcome, Error> {
        self.ensure_no_conflicts()?;
        self.run_rebase(git, &["rebase", "--continue"], None, None)
    }

    /// Drops the commit being applied and goes on with the next.
    ///
    /// # Errors
    /// git's error.
    pub fn rebase_skip(&self, git: &GitCli) -> Result<RebaseOutcome, Error> {
        self.run_rebase(git, &["rebase", "--skip"], None, None)
    }

    /// Gives up the rebase: the branch and work tree as before it started.
    ///
    /// # Errors
    /// git's error.
    pub fn rebase_abort(&self, git: &GitCli) -> Result<(), Error> {
        git.run(self.root(), &["rebase", "--abort"], None)?;
        self.forget_rebase()
    }

    /// The rebase in progress, if any; `None` too for one whose todo list is still
    /// being edited in a terminal, and for a `git am`, which shares its folder.
    ///
    /// # Errors
    /// [`Error::Read`] when git's rebase files can't be read.
    pub fn rebase_state(&self) -> Result<Option<RebaseState>, Error> {
        let Some(dir) = self.rebase_dir() else {
            return Ok(None);
        };
        let (Some(step), Some(total), Some(onto_oid), Some(head_name)) = (
            self.read_rebase_file(&["msgnum", "next"])?,
            self.read_rebase_file(&["end", "last"])?,
            self.read_rebase_file(&["onto"])?,
            self.read_rebase_file(&["head-name"])?,
        ) else {
            return Ok(None);
        };
        let step: usize = step.parse().map_err(read_err)?;
        let total: usize = total.parse().map_err(read_err)?;
        let branch = head_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&head_name)
            .to_owned();
        let subject = fs::read_to_string(dir.join("message"))
            .or_else(|_| fs::read_to_string(dir.join("msg-clean")))
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned();
        let started = self
            .rebase_record()
            .load::<Started>()?
            .filter(|s| s.onto_oid == onto_oid);
        let now = self.conflicted_paths()?;
        let mut conflicts = match &started {
            Some(s) if s.step == step => s.conflicts.clone(),
            _ => self.classify(&now)?,
        };
        mark_resolved(&mut conflicts, &now);
        let editing = now.is_empty() && dir.join("amend").exists();
        Ok(Some(RebaseState {
            branch,
            onto: started.map_or_else(|| short_oid(&onto_oid), |s| s.onto),
            step,
            total,
            subject,
            conflicts,
            editing,
        }))
    }

    /// Runs a rebase command that may stop; remembers the conflicts of the step
    /// it stopped on, and forgets everything when it finished. `todo`, when
    /// given, replaces the todo list of an interactive rebase.
    pub(crate) fn run_rebase(
        &self,
        git: &GitCli,
        args: &[&str],
        onto: Option<(&str, &str)>,
        todo: Option<&str>,
    ) -> Result<RebaseOutcome, Error> {
        if onto.is_some() && todo.is_none() {
            self.forget_rebase()?;
        }
        let mut command = Vec::new();
        let editor = if todo.is_some() || self.git_dir().join("gitgud/messages").is_dir() {
            command.extend(["-c", COMMENT_STRING]);
            self.message_editor()?
        } else {
            "true".to_owned()
        };
        command.extend(args);
        let todo_editor = todo.map(|todo| self.todo_editor(todo)).transpose()?;
        let mut env = vec![("GIT_EDITOR", editor.as_ref())];
        if let Some(editor) = &todo_editor {
            env.push(("GIT_SEQUENCE_EDITOR", editor.as_ref()));
        }
        let (code, stdout, stderr) = git.run_status_env(self.root(), &command, None, &env)?;
        if !self.rebasing() {
            self.forget_rebase()?;
            return if code == 0 {
                Ok(RebaseOutcome::Done)
            } else {
                Err(command_error(args, failure_message(&stdout, &stderr)))
            };
        }
        let paths = self.conflicted_paths()?;
        if code == FATAL || paths.is_empty() && code != 0 {
            // Stopped without a conflict (an empty commit...), or refused to leave the one it
            // is at: say why, stay in progress.
            return Err(command_error(args, failure_message(&stdout, &stderr)));
        }
        let previous = self.rebase_record().load::<Started>()?;
        let (onto, onto_oid) = match (onto, &previous) {
            (Some((name, oid)), _) => (name.to_owned(), oid.to_owned()),
            (None, Some(s)) => (s.onto.clone(), s.onto_oid.clone()),
            (None, None) => {
                let oid = self.rebase_file("onto")?;
                (short_oid(&oid), oid)
            }
        };
        let started = Started {
            onto_oid,
            onto,
            step: self
                .rebase_file_any(&["msgnum", "next"])?
                .parse()
                .map_err(read_err)?,
            conflicts: self.classify(&paths)?,
        };
        self.rebase_record().save(&started)?;
        Ok(RebaseOutcome::Stopped)
    }

    /// An editor for the commit messages a rebase asks for: the message gitgud
    /// prepared for the step being applied (`gitgud/messages/<id>`), else the
    /// message as git offers it. Plain `sh`, no other tools.
    fn message_editor(&self) -> Result<String, Error> {
        let dir = self.gitgud_dir()?;
        let script = format!(
            "#!/bin/sh\n\
             cr=$(printf '\\r')\n\
             c=\n\
             while IFS= read -r line || [ -n \"$line\" ]; do\n\
             \x20 line=${{line%$cr}}\n\
             \x20 case \"$line\" in\n\
             \x20   'pick '*|'reword '*|'edit '*|'squash '*|'fixup '*)\n\
             \x20     rest=${{line#* }}\n\
             \x20     id=${{rest%% *}}\n\
             \x20     case \"$id\" in\n\
             \x20       *[!0-9a-fA-F]*|'') ;;\n\
             \x20       *) c=$id ;;\n\
             \x20     esac\n\
             \x20     ;;\n\
             \x20 esac\n\
             done < {done}\n\
             [ -n \"$c\" ] || exit 0\n\
             m={messages}/\"$c\"\n\
             [ -f \"$m\" ] || exit 0\n\
             while IFS= read -r line || [ -n \"$line\" ]; do printf '%s\\n' \"$line\"; done < \"$m\" > \"$1\"\n\
             exit 0\n",
            done = sh_quote(&self.git_dir().join("rebase-merge/done")),
            messages = sh_quote(&dir.join("messages")),
        );
        let path = dir.join("editor.sh");
        fs::write(&path, script).map_err(read_err)?;
        Ok(format!("sh {}", sh_quote(&path)))
    }

    /// A sequence editor that replaces git's todo list with `todo`.
    fn todo_editor(&self, todo: &str) -> Result<String, Error> {
        let dir = self.gitgud_dir()?;
        let file = dir.join("todo");
        fs::write(&file, todo).map_err(read_err)?;
        let script = format!(
            "#!/bin/sh\nwhile IFS= read -r line; do printf '%s\\n' \"$line\"; done < {} > \"$1\"\n",
            sh_quote(&file)
        );
        let path = dir.join("sequence.sh");
        fs::write(&path, script).map_err(read_err)?;
        Ok(format!("sh {}", sh_quote(&path)))
    }

    pub(crate) fn gitgud_dir(&self) -> Result<std::path::PathBuf, Error> {
        let dir = self.git_dir().join("gitgud");
        fs::create_dir_all(&dir).map_err(read_err)?;
        Ok(dir)
    }

    fn rebase_dir(&self) -> Option<PathBuf> {
        let git_dir = self.git_dir();
        let merge = git_dir.join("rebase-merge");
        if merge.is_dir() {
            return Some(merge);
        }
        let apply = git_dir.join("rebase-apply");
        if apply.is_dir() {
            return Some(apply);
        }
        None
    }

    pub(crate) fn rebasing(&self) -> bool {
        self.rebase_dir().is_some()
    }

    /// Whether what stopped is a `git am`, not a rebase.
    pub(crate) fn applying_mail(&self) -> bool {
        self.git_dir().join("rebase-apply/applying").exists()
    }

    fn rebase_file(&self, name: &str) -> Result<String, Error> {
        self.rebase_file_any(&[name])
    }

    fn rebase_file_any(&self, names: &[&str]) -> Result<String, Error> {
        self.read_rebase_file(names)?
            .ok_or_else(|| Error::Refused("no rebase is in progress".into()))
    }

    /// The first of `names` git keeps for the rebase in progress.
    fn read_rebase_file(&self, names: &[&str]) -> Result<Option<String>, Error> {
        let Some(dir) = self.rebase_dir() else {
            return Ok(None);
        };
        for name in names {
            match fs::read_to_string(dir.join(name)) {
                Ok(s) => return Ok(Some(s.trim().to_owned())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(read_err(e)),
            }
        }
        Ok(None)
    }

    fn rebase_record(&self) -> crate::state_file::StateFile {
        crate::state_file::StateFile::new(self, "rebase.json")
    }

    pub(crate) fn forget_rebase(&self) -> Result<(), Error> {
        let dir = self.git_dir().join("gitgud");
        match fs::remove_dir_all(dir.join("messages")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
            _ => {}
        }
        for file in ["editor.sh", "sequence.sh", "todo"] {
            match fs::remove_file(dir.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                _ => {}
            }
        }
        self.rebase_record().forget()
    }
}

/// `path` as a single-quoted `sh` word, with forward slashes.
fn sh_quote(path: &std::path::Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    format!("'{}'", p.replace('\'', r"'\''"))
}
