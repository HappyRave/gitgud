use std::collections::HashMap;

use gitgud_core::branches::{Branches, CheckoutOption};
use gitgud_core::config::{self, IdentityConfig, ToolDiagnostics};
use gitgud_core::diff::{CommitDetail, FileDiff};
use gitgud_core::git::{self, GitInfo};
use gitgud_core::git_tools::{self, GitInventory};
use gitgud_core::hosting;
use gitgud_core::ignore::IgnoreScope;
use gitgud_core::remote::{PullStrategy, PushInfo};
use gitgud_core::remotes::RemoteInfo;
use gitgud_core::repo::Error;
use gitgud_core::session::{Opened, PullResult, Session};
use gitgud_core::stacks::BranchStack;
use gitgud_core::stash::StashEntry;
use gitgud_core::tags::TagInfo;
use tauri::{AppHandle, Manager, Runtime, State};

async fn remote_mutate<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    op: impl FnOnce(&Session) -> Result<Vec<RemoteInfo>, Error> + Send + 'static,
) -> Result<Vec<RemoteInfo>, Error> {
    crate::blocking(app, move |app| {
        let out = op(&app.state::<Session>())?;
        crate::emit(app, crate::REPO_CHANGED, id);
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn fetch<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    prune: Option<bool>,
) -> Result<Opened, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .fetch(id, prune.unwrap_or(false), |progress| {
                crate::emit_task_progress(app, id, "fetch", progress);
            })
    })
    .await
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
) -> Result<PullResult, Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .pull(id, strategy, remember.unwrap_or(false), |progress| {
                crate::emit_task_progress(app, id, "pull", progress);
            })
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
    force_with_lease: bool,
) -> Result<Opened, Error> {
    crate::blocking(app, move |app| {
        let target = remote_branch.as_deref().unwrap_or(&branch);
        app.state::<Session>().push(
            id,
            &remote,
            &branch,
            target,
            set_upstream,
            force_with_lease,
            |progress| crate::emit_task_progress(app, id, "push", progress),
        )
    })
    .await
}

#[tauri::command]
pub async fn push_tag<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    remote: String,
    name: String,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .push_tag_with_progress(id, &remote, &name, |progress| {
                crate::emit_task_progress(app, id, "push", progress);
            })
    })
    .await
}

#[tauri::command]
pub async fn delete_remote_tag<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    remote: String,
    name: String,
) -> Result<(), Error> {
    crate::blocking(app, move |app| {
        app.state::<Session>()
            .delete_remote_tag_with_progress(id, &remote, &name, |progress| {
                crate::emit_task_progress(app, id, "push", progress);
            })
    })
    .await
}

#[tauri::command]
pub async fn remote_set_url<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    name: String,
    url: String,
    push: bool,
) -> Result<Vec<RemoteInfo>, Error> {
    remote_mutate(app, id, move |s| s.remote_set_url(id, &name, &url, push)).await
}

#[tauri::command]
pub async fn remote_add<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    name: String,
    url: String,
) -> Result<Vec<RemoteInfo>, Error> {
    remote_mutate(app, id, move |s| s.remote_add(id, &name, &url)).await
}

#[tauri::command]
pub async fn remote_rename<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    from: String,
    to: String,
) -> Result<Vec<RemoteInfo>, Error> {
    remote_mutate(app, id, move |s| s.remote_rename(id, &from, &to)).await
}

#[tauri::command]
pub async fn remote_remove<R: Runtime>(
    app: AppHandle<R>,
    id: u32,
    name: String,
) -> Result<Vec<RemoteInfo>, Error> {
    remote_mutate(app, id, move |s| s.remote_remove(id, &name)).await
}

#[tauri::command]
pub async fn git_info() -> Result<GitInfo, git::Error> {
    tauri::async_runtime::spawn_blocking(git::locate)
        .await
        .map_err(|e| git::Error::Spawn {
            path: "git".into(),
            source: std::io::Error::other(e.to_string()),
        })?
}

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
pub async fn git_install_system() -> Result<(), Error> {
    git_tools::install_system_git()
}

#[tauri::command]
pub async fn git_config_compare<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<git_tools::ConfigRow>, Error> {
    crate::blocking(app, |_| git_tools::compare_installed_config()).await
}

session_cmd!(branches(id: u32) -> Branches => |s| s.get(id)?.repo.branches());
session_cmd!(branch_times(id: u32) -> HashMap<String, i64> => |s| s.get(id)?.repo.branch_times());
session_cmd!(checkout(id: u32, branch: String) -> Opened => |s| s.checkout(id, &branch));
session_cmd!(create_branch(id: u32, name: String, at: Option<String>, checkout: bool) -> Opened => |s| {
    s.create_branch(id, &name, at.as_deref(), checkout)
});
session_cmd!(rename_branch(id: u32, old: String, new: String) -> Opened => |s| s.rename_branch(id, &old, &new));
session_cmd!(delete_branch(id: u32, name: String, force: bool) -> Opened => |s| s.delete_branch(id, &name, force));
session_cmd!(set_upstream(id: u32, branch: String, upstream: Option<String>) -> Opened => |s| {
    s.set_upstream(id, &branch, upstream.as_deref())
});
session_cmd!(checkout_remote(id: u32, remote_branch: String, local_name: String) -> Opened => |s| {
    s.checkout_remote(id, &remote_branch, &local_name)
});
session_cmd!(checkout_options(id: u32, commit: String) -> Vec<CheckoutOption> => |s| s.get(id)?.repo.checkout_options(&commit));
session_cmd!(checkout_option(id: u32, option: CheckoutOption) -> Opened => |s| s.checkout_option(id, &option));
session_cmd!(stash_and_checkout(id: u32, option: CheckoutOption) -> Opened => |s| s.stash_and_checkout(id, &option));
session_cmd!(branch_stacks(id: u32) -> Vec<BranchStack> => |s| s.branch_stacks(id));
session_cmd!(restack(id: u32, top_branch: String, onto: String) -> Opened => |s| s.restack(id, &top_branch, &onto));
session_cmd!(tags(id: u32) -> Vec<TagInfo> => |s| s.tags(id));
session_cmd!(create_tag(id: u32, name: String, target: Option<String>, message: Option<String>) -> Opened => |s| {
    s.create_tag(id, &name, target.as_deref(), message.as_deref())
});
session_cmd!(delete_tag(id: u32, name: String) -> Opened => |s| s.delete_tag(id, &name));
session_cmd!(stashes(id: u32) -> Vec<StashEntry> => |s| s.get(id)?.repo.stashes());
session_cmd!(stash_detail(id: u32, index: usize) -> CommitDetail => |s| s.get(id)?.repo.stash_detail(index));
session_cmd!(stash_file_diff(id: u32, index: usize, path: String, ignore_whitespace: Option<bool>) -> FileDiff => |s| {
    s.get(id)?.repo.stash_file_diff_with(index, &path, ignore_whitespace.unwrap_or(false))
});
session_cmd!(stash_save(id: u32, message: Option<String>, include_untracked: bool) -> Opened => |s| {
    s.stash_save(id, message.as_deref(), include_untracked)
});
session_cmd!(stash_files(id: u32, message: Option<String>, paths: Vec<String>) -> Opened => |s| {
    s.stash_files(id, message.as_deref(), &paths)
});
session_cmd!(ignore_path(id: u32, path: String, scope: IgnoreScope) -> Opened => |s| s.ignore(id, &path, scope));
session_cmd!(stash_apply(id: u32, index: usize) -> Opened => |s| s.stash_apply(id, index));
session_cmd!(stash_pop(id: u32, index: usize) -> Opened => |s| s.stash_pop(id, index));
session_cmd!(stash_drop(id: u32, index: usize) -> Opened => |s| s.stash_drop(id, index));
session_cmd!(push_info(id: u32, remote: Option<String>) -> PushInfo => |s| s.get(id)?.repo.push_info(remote.as_deref()));
session_cmd!(delete_remote_branch(id: u32, remote: String, branch: String) -> Opened => |s| {
    s.delete_remote_branch(id, &remote, &branch)
});
session_cmd!(background_refresh(id: u32, min_age_secs: Option<u64>) -> bool => |s| {
    s.background_refresh(id, min_age_secs.unwrap_or(600))
});
session_cmd!(pr_url(id: u32, branch: String) -> Option<String> => |s| s.get(id)?.repo.pr_url(&branch));
session_cmd!(pr_url_with_base(id: u32, branch: String, base: Option<String>) -> Option<String> => |s| {
    s.pr_url_with_base(id, &branch, base.as_deref())
});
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
session_cmd!(tool_diagnostics() -> ToolDiagnostics => |s| {
    let info = git::locate()?;
    Ok(config::tool_diagnostics(&*s.git()?, &info))
});
