use std::collections::HashSet;

use super::state::{State, tip_in};
use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

/// One `branch.<name>.<key>` value of the repo's own config, `branch` as a full ref name.
pub(super) type BranchValue = (String, String, String);

/// Every `[branch "..."]` value in `.git/config`: git drops a branch's when it goes.
pub(super) fn read(repo: &Repo) -> Result<Vec<BranchValue>, Error> {
    let path = repo.gix().common_dir().join("config");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let file = gix::config::File::from_path_no_includes(path, gix::config::Source::Local)
        .map_err(read_err)?;
    let mut values = Vec::new();
    for section in file.sections_by_name("branch").into_iter().flatten() {
        let Some(name) = section.header().subsection_name() else {
            continue;
        };
        let branch = format!("refs/heads/{name}");
        let keys: HashSet<String> = section
            .value_names()
            .map(|key| key.to_ascii_lowercase())
            .collect();
        for key in keys {
            for value in section.values(&key) {
                values.push((branch.clone(), key.clone(), value.to_string()));
            }
        }
    }
    values.sort();
    Ok(values)
}

/// Keeps the config of the branches only one of `before` and `after` has.
pub(super) fn prune_kept_branches(before: &mut State, after: &mut State) {
    let gone_or_new =
        |branch: &str| tip_in(before, branch).is_some() != tip_in(after, branch).is_some();
    let keep = |values: &[BranchValue]| -> Vec<BranchValue> {
        values
            .iter()
            .filter(|(branch, ..)| gone_or_new(branch))
            .cloned()
            .collect()
    };
    let kept = (keep(&before.branch_config), keep(&after.branch_config));
    (before.branch_config, after.branch_config) = kept;
}

/// Gives the branches that `to` has and `from` hasn't their config back, and drops
/// that of the ones it hasn't.
pub(super) fn restore(
    repo: &Repo,
    git: &GitCli,
    from: &State,
    to: &State,
    moved: &[String],
) -> Result<(), Error> {
    let now = read(repo)?;
    for branch in moved {
        if tip_in(from, branch).is_some() == tip_in(to, branch).is_some() {
            continue;
        }
        let section = format!("branch.{}", branch.trim_start_matches("refs/heads/"));
        if now.iter().any(|(b, ..)| b == branch) {
            let args = ["config", "--local", "--remove-section", &section];
            git.run(repo.root(), &args, None)?;
        }
        for (_, key, value) in to.branch_config.iter().filter(|(b, ..)| b == branch) {
            let name = format!("{section}.{key}");
            let args = ["config", "--local", "--add", &name, value];
            git.run(repo.root(), &args, None)?;
        }
    }
    Ok(())
}
