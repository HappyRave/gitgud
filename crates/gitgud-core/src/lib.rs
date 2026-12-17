pub mod agent_setup;
pub mod ai;
pub mod app_stats;
mod atomic_file;
pub mod audio;
mod bin_io;
pub mod blame;
pub mod branches;
mod cache_bag;
pub mod caches;
pub mod change_stats;
mod changed_paths;
pub mod cli;
mod clock;
pub mod clone;
pub mod compare;
pub mod config;
pub mod diff;
mod disk_cache;
pub mod failure;
pub mod find_repos;
pub mod font;
pub mod git;
pub mod git_choice;
pub mod git_tools;
pub mod gpu_texture;
pub mod graph;
pub mod history;
pub mod hosting;
pub mod ignore;
mod ignored_dirs;
pub mod image;
mod job;
pub mod jobs;
pub use jobs::history as job_history;
pub mod launch;
pub mod lfs;
pub mod library;
pub mod merge;
mod merge_chain;
pub mod model;
pub mod oplog;
mod oplog_files;
pub mod ops;
pub mod overlap;
pub mod partial_lfs;
pub mod paths;
pub mod preview;
mod prewarm;
mod process_util;
pub mod progress;
pub mod proposals;
pub mod rebase;
pub mod remote;
pub mod remote_url;
pub mod remotes;
pub mod repo;
pub mod repo_state;
pub mod scene_watch;
pub mod sequencer;
pub mod session;
pub mod snapshot;
pub mod ssh;
pub mod stacks;
pub mod stash;
mod state_file;
pub mod sync;
pub mod table;
mod tag_order;
pub mod tags;
pub mod task;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod unity;
pub mod unity_merge;
mod unity_scan;
pub mod unity_yaml;
pub mod video;
pub mod watch;
pub mod worktree;
pub mod worktrees;

/// gitgud's version: the build's own (`GITGUD_VERSION`, which dev builds set), else the crate's.
pub const APP_VERSION: &str = match option_env!("GITGUD_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A number from the environment, in debug builds only, so e2e tests can reach a limit sooner.
fn debug_env(name: &str) -> Option<u64> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var(name).ok()?.parse().ok()
}
