# 04 — Core Session, Jobs & Watchers

`crates/gitgud-core` orchestrates open repositories, background scheduling, job history, file watching, the Library store, and hosting integrations — with **no Tauri dependency**.

## `Session` & `RepoSlot` (`session/`)

Each open tab maps to an integer `id` holding an `OpenRepo`:

- `repo: Arc<Repo>` — `gitgud-git` handle (`gix` + `CacheBag`).
- `graph: Arc<Graph>` — CSR `Topology` + `Layout`.
- `slot: Arc<RepoSlot>` — per-repo locks, cancel slots (`prediction`, `scene_lfs`), `preview`, `predicted`, `status` cache, `watched` dirty tracker.
- `open_tab` starts the watcher and reads history without waiting for working-tree status (`status_pending = true` until the first `refresh`).

### Write Serialization (`session/write.rs`, `session/tasks.rs`)

- Every mutating call passes through `Session::write*` (or `exclusive_no_files` for metadata-only ops like removing an unreadable proposal or pruning the op log).
- A write that moves HEAD and the index but no file (a commit, or undoing or redoing one) patches the kept status with the paths the index moved, and the submodules, instead of reading every file again.
- `Tasks::wait_turn` serializes per-repo foreground tasks against a `Condvar`. It **drops the `Session::tasks` mutex before calling `job.waiting(...)`** and suppresses duplicate reason notifications so IPC/taskbar updates never run under lock.
- Background tasks yield automatically when a foreground task arrives for the same repo.

### `Keeper` Background Scheduler (`session/keeper.rs`)

One `gitgud-keeper` thread runs per open repo, active only while its tab is shown (`set_repo_shown`):

- Periodic background fetch (default 120 s; `GITGUD_FETCH_EVERY` in debug).
- LFS prefetch & lock refresh (`Locks`).
- Overlap radar (predicts merge conflicts against upstream/trunk using `git merge-file` without touching the work tree).
- Partial LFS follow checks (new scenes/open Unity scene offers).
- Emits `News` over the Tauri `repo-news` event. `warm_guid_index` (`session/upkeep.rs`) checks `find_unity_root` inside the spawned background thread so synchronous `set_repo_shown` never stalls the command thread on disk I/O.

## Jobs & Traffic Ledger (`jobs/`, `traffic.rs`)

```mermaid
flowchart LR
    Work["Write / Network / Clone / LFS / Update / Maintenance"] --> Jobs["Jobs Registry<br/>(PARALLEL_NETWORK = 3)"]
    Jobs -- "notify_lock" --> Forward["commands::jobs::forward"]
    Forward -- "job / jobs-dropped" --> UI["JobsDrawer (Frontend)"]
    Forward -- "Taskbar::Idle/Busy/Percent" --> Win["Windows Taskbar Progress"]
    Jobs -- "Drop / before_exit flush" --> Disk["jobs.json"]
    Work -- "Moved { down, up }" --> Traffic["traffic.rs<br/>(Drop saves merged HashMap)"]
    Traffic --> TDisk["traffic.json (30 days)"]
```

- `jobs::enter(handle)` binds a job handle to thread-local storage (explicitly propagated into `map_bounded` workers in `session/library.rs`).
- `jobs::take_failed()` attaches the failing `JobId` to `JobError` inside `with_job_error` / `with_job_error_app`.
- `traffic.rs` releases its mutex before acquiring `FileLock`/disk I/O and merges per-repo/day/kind counters on save so concurrent gitgud processes never clobber each other.

## File Watching (`watch.rs`, `ignored_dirs.rs`, `sync.rs`)

- Watches the repo root, top-level folders that aren't ignored or that hold a file git follows, `.git` (`HEAD`, `index`, `refs`), and sequencer directories (`rebase-merge`, `rebase-apply`, `sequencer`).
- `PauseState` tracks nested pause counts during gitgud's own writes; `Filter::git_change` ignores internal churn when `paused > 0`.
- Debounces bursts (`100 ms`, max `1 s`) and tracks bounded dirty paths (`MAX_PATCH_PATHS = 64`) for incremental status patching. `metas_moved` says when a `.meta` file or a folder moved: only then, or when it follows a link, is the GUID index read again.
- `Coalesced` ensures at most one status-count worker runs per repo at a time, with one trailing pass if new events arrived mid-run (guarded by `FinishRun` drop guard).
- `IgnoredDirs` caches up to `4096` known ignored folders and an `Option<gix::worktree::Index>` cleared on `forget()`.
- `watch::RepoWatcher` stops cleanly via `Msg::Stop` + `JoinHandle::join()` on `Drop`.

## Library, Proposals & Hosting

- **`LibraryStore` (`library/`):** Persists open tabs, folders, cached summaries, and last lock counts in `library.json`. Re-reads concurrent writes from sibling gitgud processes under a file lock; recovers/refuses corrupt files without overwriting them (`Error::LibraryDamaged`).
- **`Proposals` (`proposals/`):** Builds isolated commits using a temporary `GIT_INDEX_FILE` under `refs/gitgud/proposals/<id>` and metadata JSON in `.git/gitgud/proposals/<id>.json`. Approval commits via `git commit` (so hooks/signing run), checks `commits_undone`, and records `Review { id, ... }` in the `OpLog` so undo/redo returns `Reverted.proposal_id` directly to the frontend.
- **`Hosting` (`hosting.rs`):** Queries GitHub, GitLab, and Bitbucket APIs using `ureq` + `platform-verifier`. Validates every pagination URL against the API origin, and paginates both repositories and Bitbucket `/user/workspaces` across `next` links up to `MAX_PAGES`.
