pub mod agent_setup;
pub mod atomic_file;
pub mod blame;
pub mod branches;
mod cache_bag;
pub mod change_stats;
mod changed_paths;
pub mod cli;
pub mod clock;
pub mod compare;
pub mod composition;
pub mod config;
mod conflicts;
pub mod diff;
pub mod disk_space;
pub mod failure;
mod fetch;
pub mod file_lock;
pub mod git;
pub mod git_choice;
pub mod graph;
pub mod history;
pub mod ignore;
mod ignored_dirs;
mod index_copy;
mod index_diff;
pub mod job;
pub mod jobs;
pub use jobs::history as job_history;
pub mod lfs;
pub mod merge;
mod merge_chain;
pub mod oplog;
mod oplog_files;
pub mod ops;
pub mod overlap;
pub mod paths;
mod prewarm;
mod process_util;
pub mod progress;
pub mod proposals;
pub mod rebase;
pub mod reflog;
pub mod remote;
pub mod remote_url;
pub mod remotes;
pub mod repo;
pub mod repo_state;
pub mod reversions;
pub mod sequencer;
pub mod snapshot;
pub mod stacks;
pub mod stash;
mod state_file;
pub mod sync;
mod tag_order;
pub mod tags;
pub mod task;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod traffic;
mod transfer;
mod undone_lines;
pub mod unity_meta;
pub mod unity_scan;
pub mod version;
pub mod watch;
pub mod worktree;
pub mod worktrees;

/// gitgud's version: the build's own (`GITGUD_VERSION`, which dev builds set), else the crate's.
pub const APP_VERSION: &str = match option_env!("GITGUD_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// A number from the environment, in debug builds only, so e2e tests can reach a limit sooner.
pub fn debug_env(name: &str) -> Option<u64> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var(name).ok()?.parse().ok()
}
