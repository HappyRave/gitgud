use std::path::Path;

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

/// Where `lfs.fetchinclude` lives, relative to the folder of `.git/config` that
/// includes it: the list can pass Windows' 32k command-line limit, so it is
/// written to a file, never passed to `git config`.
const INCLUDE_CONFIG: &str = "gitgud/lfs-include.config";

fn is_linked_worktree(repo: &Repo) -> bool {
    repo.git_dir() != repo.gix().common_dir()
}

pub(super) fn include_config_path(repo: &Repo) -> std::path::PathBuf {
    if is_linked_worktree(repo) {
        repo.git_dir().join(INCLUDE_CONFIG)
    } else {
        repo.gix().common_dir().join(INCLUDE_CONFIG)
    }
}

fn include_config_spec(repo: &Repo, file: &Path) -> (String, &'static str, bool) {
    if is_linked_worktree(repo) {
        (
            file.to_string_lossy().replace('\\', "/"),
            "--worktree",
            true,
        )
    } else {
        (INCLUDE_CONFIG.to_owned(), "--local", false)
    }
}

pub(super) fn restore_include_config(git: &GitCli, repo: &Repo, body: &str) -> Result<(), Error> {
    let root = repo.root();
    let file = include_config_path(repo);
    let (spec, scope, worktree) = include_config_spec(repo, &file);
    let pattern = format!("^{}$", escape_regex(&spec));
    if worktree {
        enable_worktree_config(git, root)?;
    }
    crate::atomic_file::write_atomic(&file, body.as_bytes(), true).map_err(read_err)?;
    git.run(
        root,
        &[
            "config",
            scope,
            "--replace-all",
            "include.path",
            &spec,
            &pattern,
        ],
        None,
    )
    .map(drop)
}

fn enable_worktree_config(git: &GitCli, root: &Path) -> Result<(), Error> {
    let (status, stdout, _) = git.run_status(
        root,
        &["config", "--local", "--get", "core.repositoryformatversion"],
        None,
    )?;
    if status != 0 || stdout.trim() == "0" {
        git.run(
            root,
            &["config", "--local", "core.repositoryformatversion", "1"],
            None,
        )?;
    }
    git.run(
        root,
        &["config", "--local", "extensions.worktreeConfig", "true"],
        None,
    )?;
    Ok(())
}

fn escape_regex(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if matches!(
            c,
            '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Sets `lfs.fetchinclude` to `value`, or removes it for `None` (every file wanted).
pub(super) fn set_fetchinclude(
    git: &GitCli,
    repo: &Repo,
    value: Option<&str>,
) -> Result<(), Error> {
    let root = repo.root();
    let file = include_config_path(repo);
    let (spec, scope, worktree) = include_config_spec(repo, &file);
    let pattern = format!("^{}$", escape_regex(&spec));
    let body = value.map(|v| {
        let escaped = v
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\t', "\\t")
            .replace('\r', "\\r")
            .replace('\n', "\\n");
        format!("[lfs]\n\tfetchinclude = \"{escaped}\"\n")
    });
    // Writing the config wakes the watcher, so a download retried as it was must not.
    if let Some(body) = &body
        && std::fs::read(&file).is_ok_and(|now| now == body.as_bytes())
        && git
            .run_status(
                root,
                &["config", scope, "--get", "include.path", &pattern],
                None,
            )?
            .0
            == 0
    {
        return Ok(());
    }
    if worktree {
        enable_worktree_config(git, root)?;
    }
    // A value an older gitgud wrote straight into .git/config would win over the include.
    config_unset(git, root, scope, &["--unset-all", "lfs.fetchinclude"])?;
    let Some(body) = body else {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
            _ => {}
        }
        return config_unset(git, root, scope, &["--unset-all", "include.path", &pattern]);
    };
    crate::atomic_file::write_atomic(&file, body.as_bytes(), true).map_err(read_err)?;
    git.run(
        root,
        &[
            "config",
            scope,
            "--replace-all",
            "include.path",
            &spec,
            &pattern,
        ],
        None,
    )
    .map(drop)
}

/// `git config <scope> <args>` that removes entries; none being there is fine (exit 5).
fn config_unset(git: &GitCli, root: &Path, scope: &str, args: &[&str]) -> Result<(), Error> {
    let mut all = vec!["config", scope];
    all.extend_from_slice(args);
    match git.run_status(root, &all, None)? {
        (0 | 5, ..) => Ok(()),
        (_, stdout, stderr) => Err(crate::cli::command_error(
            &all,
            crate::cli::failure_message(&stdout, &stderr),
        )),
    }
}
