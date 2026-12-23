use std::collections::HashMap;

use gitgud_core::branches::CheckoutOption;
use gitgud_core::config::{self, IdentityConfig};
use gitgud_core::diff::CommitDetail;
use gitgud_core::git::{self, GitInfo};
use gitgud_core::git_tools::{self, GitInventory};
use gitgud_core::hosting;
use gitgud_core::ignore::IgnoreScope;
use gitgud_core::remote::{PullStrategy, PushInfo, PushSpec};
use gitgud_core::remotes::RemoteInfo;
use gitgud_core::repo::Error;
use gitgud_core::session::{Opened, PullResult, PushResult, Session};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::JobError;

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RemoteOp {
    SetUrl {
        name: String,
        url: String,
        push: bool,
    },
    Add {
        name: String,
        url: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Remove {
        name: String,
    },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BranchOp {
    Checkout {
        branch: String,
    },
    Create {
        name: String,
        at: Option<String>,
        checkout: bool,
    },
    Rename {
        old: String,
        new: String,
    },
    Delete {
        name: String,
        force: bool,
    },
    DeleteRemote {
        remote: String,
        branch: String,
    },
    SetUpstream {
        branch: String,
        upstream: Option<String>,
    },
    CheckoutRemote {
        remote_branch: String,
        local_name: String,
    },
    CheckoutOption {
        option: CheckoutOption,
    },
    StashAndCheckout {
        option: CheckoutOption,
    },
    Restack {
        top_branch: String,
        onto: String,
    },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StashOp {
    Save {
        message: Option<String>,
        include_untracked: bool,
    },
    Files {
        message: Option<String>,
        paths: Vec<String>,
    },
    /// `stash`: the stash commit's id, since `stash@{n}` moves with every new stash.
    Apply {
        stash: String,
    },
    Pop {
        stash: String,
    },
    Drop {
        stash: String,
    },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TagOp {
    Create {
        name: String,
        target: Option<String>,
        message: Option<String>,
    },
    Delete {
        name: String,
    },
}

#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RemoteTagOp {
    Push { remote: String, name: String },
    Delete { remote: String, name: String },
}

#[tauri::command]
pub async fn fetch<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    prune: Option<bool>,
) -> Result<Opened, JobError> {
    crate::with_job_error(app, move |s| s.fetch(id, prune.unwrap_or(false))).await
}

/// Cancels any running remote task (fetch, pull, push, tag push/delete) on repo `id`.
#[tauri::command]
pub async fn cancel_task(session: State<'_, Session>, id: u32) -> Result<bool, Error> {
    Ok(session.cancel(id))
}

#[tauri::command]
pub async fn pull<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    strategy: PullStrategy,
    remember: Option<bool>,
) -> Result<PullResult, JobError> {
    crate::with_job_error(app, move |s| {
        s.pull(id, strategy, remember.unwrap_or(false))
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn push<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    remote: String,
    branch: String,
    remote_branch: Option<String>,
    set_upstream: bool,
    lease: Option<String>,
    unlock: Vec<String>,
) -> Result<PushResult, JobError> {
    crate::with_job_error(app, move |s| {
        let push = PushSpec {
            remote: &remote,
            branch: &branch,
            remote_branch: remote_branch.as_deref().unwrap_or(&branch),
            set_upstream,
            lease: lease.as_deref(),
        };
        s.push(id, push, &unlock)
    })
    .await
}

#[tauri::command]
pub async fn remote_tag_op<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    op: RemoteTagOp,
) -> Result<(), JobError> {
    crate::with_job_error(app, move |s| match op {
        RemoteTagOp::Push { remote, name } => s.push_tag(id, &remote, &name),
        RemoteTagOp::Delete { remote, name } => s.delete_remote_tag(id, &remote, &name),
    })
    .await
}

#[tauri::command]
pub async fn remote_mutate<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    op: RemoteOp,
) -> Result<Vec<RemoteInfo>, Error> {
    crate::blocking(app, move |app| {
        let s = app.state::<Session>();
        let out = match op {
            RemoteOp::SetUrl { name, url, push } => s.remote_set_url(id, &name, &url, push)?,
            RemoteOp::Add { name, url } => s.remote_add(id, &name, &url)?,
            RemoteOp::Rename { from, to } => s.remote_rename(id, &from, &to)?,
            RemoteOp::Remove { name } => s.remote_remove(id, &name)?,
        };
        crate::emit_repo_changed(app, id, None);
        Ok(out)
    })
    .await
}

session_cmd!(git_info() -> GitInfo => |s| Ok(s.git()?.info()));

#[tauri::command]
pub async fn git_inventory<R: Runtime>(app: AppHandle<R>) -> Result<GitInventory, Error> {
    crate::blocking(app, |_| Ok(git_tools::inventory(&git::GitChoice::load()))).await
}

#[tauri::command]
pub async fn git_latest<R: Runtime>(app: AppHandle<R>) -> Result<git_tools::LatestGit, Error> {
    crate::blocking(app, |app| {
        git_tools::latest_git(&*app.state::<Session>().git()?)
    })
    .await
}

#[tauri::command]
pub async fn remote_repos<R: Runtime>(
    app: AppHandle<R>,
    host: hosting::Host,
    login: hosting::Login,
) -> Result<hosting::HostRepos, Error> {
    crate::blocking(app, move |app| {
        hosting::list_repos(&*app.state::<Session>().git()?, host, login)
    })
    .await
}

#[tauri::command]
pub async fn git_update_system<R: Runtime>(
    app: AppHandle<R>,
) -> Result<git_tools::SystemUpdate, Error> {
    crate::blocking(app, |_| git_tools::update_system_git()).await
}

#[tauri::command]
pub async fn git_install_system<R: Runtime>(app: AppHandle<R>) -> Result<(), Error> {
    crate::blocking(app, |_| git_tools::install_system_git()).await
}

#[tauri::command]
pub async fn git_config_compare<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<git_tools::ConfigRow>, Error> {
    crate::blocking(app, |_| git_tools::compare_installed_config()).await
}

session_cmd!(branch_times(id: u32) -> HashMap<String, i64> => |s| s.get(id)?.repo.branch_times());
session_cmd!(branch_op(id: u32, op: BranchOp) -> Opened => |s| match op {
    BranchOp::Checkout { branch } => s.checkout(id, &branch),
    BranchOp::Create { name, at, checkout } => s.create_branch(id, &name, at.as_deref(), checkout),
    BranchOp::Rename { old, new } => s.rename_branch(id, &old, &new),
    BranchOp::Delete { name, force } => s.delete_branch(id, &name, force),
    BranchOp::DeleteRemote { remote, branch } => s.delete_remote_branch(id, &remote, &branch),
    BranchOp::SetUpstream { branch, upstream } => s.set_upstream(id, &branch, upstream.as_deref()),
    BranchOp::CheckoutRemote { remote_branch, local_name } => s.checkout_remote(id, &remote_branch, &local_name),
    BranchOp::CheckoutOption { option } => s.checkout_option(id, &option),
    BranchOp::StashAndCheckout { option } => s.stash_and_checkout(id, &option),
    BranchOp::Restack { top_branch, onto } => s.restack(id, &top_branch, &onto),
});
session_cmd!(checkout_options(id: u32, commit: String) -> Vec<CheckoutOption> => |s| s.get(id)?.repo.checkout_options(&commit));
session_cmd!(tag_op(id: u32, op: TagOp) -> Opened => |s| match op {
    TagOp::Create { name, target, message } => s.create_tag(id, &name, target.as_deref(), message.as_deref()),
    TagOp::Delete { name } => s.delete_tag(id, &name),
});
session_cmd!(stash_detail(id: u32, index: usize) -> CommitDetail => |s| s.get(id)?.repo.stash_detail(index));
session_cmd!(stash_op(id: u32, op: StashOp) -> Opened => |s| match op {
    StashOp::Save { message, include_untracked } => s.stash_save(id, message.as_deref(), include_untracked),
    StashOp::Files { message, paths } => s.stash_files(id, message.as_deref(), &paths),
    StashOp::Apply { stash } => s.stash_apply(id, &stash),
    StashOp::Pop { stash } => s.stash_pop(id, &stash),
    StashOp::Drop { stash } => s.stash_drop(id, &stash),
});
session_cmd!(ignore_path(id: u32, path: String, scope: IgnoreScope) -> Opened => |s| s.ignore(id, &path, scope));
session_cmd!(push_info(id: u32, remote: Option<String>) -> PushInfo => |s| s.get(id)?.repo.push_info(remote.as_deref()));
session_cmd!(pr_url(id: u32, branch: String) -> Option<String> => |s| s.get(id)?.repo.pr_url(&branch));
session_cmd!(remote_list(id: u32) -> Vec<RemoteInfo> => |s| s.remote_list(id));
session_cmd!(config_get_identity(id: Option<u32>) -> IdentityConfig => |s| {
    let git = &*s.git()?;
    match id {
        Some(repo_id) => config::read_identity(git, Some(s.get(repo_id)?.repo.root())),
        None => config::read_identity(git, None),
    }
});
session_cmd!(config_set_identity(id: Option<u32>, name: String, email: String) -> () => |s| {
    if let Some(repo_id) = id {
        s.set_repo_identity(repo_id, &name, &email).map(drop)
    } else {
        config::write_identity(&*s.git()?, None, &name, &email)
    }
});
session_cmd!(git_set_choice(choice: git::GitChoice) -> GitInventory => |s| {
    s.set_git_choice(&choice)?;
    Ok(git_tools::inventory(&choice))
});
session_cmd!(git_check_remote(id: u32) -> git_tools::RemoteCheck => |s| s.check_remote(id));
