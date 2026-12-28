# gitgud-git: op log & snapshots

The rules every write must follow are in the root `CLAUDE.md`; this is how the op log keeps them.

## What is stored

- `oplog/` (`state.rs` captures, `restore.rs` undoes, `retention.rs` prunes) and `oplog_files.rs` store HEAD, local branch tips, merge/rebase/sequencer state, and deduplicated zstd-compressed `.git/index` copies in `.git/gitgud/oplog/`. Recording starts no git process.
- Index copies drop the sizes of entries as recent as the index itself (`index_copy.rs`), so git rereads those files.
- Each action, undo and redo is written to `pending.json` before it starts (`pending.rs`). One gitgud died in is recorded as "… (interrupted)" on the next open or write.
- `oplog.lock` (`FileLock`) lets one process at a time into a log.

## Undo and redo

- They hold `index.lock`, and refuse on external HEAD/staged changes or locked work-tree files.
- `drift.rs` finds what happened since an action and words it (`Drift`): undo and redo refuse with it, `RepoState::undo_drift` greys the button, and `OpLog::listed` places it between entries. A new thing undo must refuse on goes in `OpLog::drift`, so all of them say it. The state read must never fail over it: `undo_drift` answers `None` when it can't tell.
- `undo_to` checks every step first (`ensure_reaches`), so a restore moves nothing rather than stopping halfway.
- Refs move in one `update-ref --stdin` transaction (two when a deleted ref blocks a new one, as `a` does `a/b`).
- Undo and rollback never move a branch another worktree is on (`branches_to_move`).

## Destructive actions

- They take scoped work-tree snapshots pinned under `refs/gitgud/snapshots` (`Snapshots::take_scoped`), and refuse up front when another program holds one of their files.
- They are taken back whole when git stops halfway or leaves files behind while reporting success, as `git switch` and `git merge --abort` do (`OpLog::settle`, `half_done.rs`).
- Steps that end in commit hooks use `record_continue`.

- Approving a proposal goes through `record_approval`: `State::review` keeps its status and message, so undo, redo and rollback move the proposal and its hidden ref too. `stage_proposal` only stages, and leaves a failure for the op log to take back; `approve_proposal` commits, and refuses while anything else is staged.

## Commits that undo earlier work

- `commit_with` and `approve_proposal` refuse them with `Error::UndoesCommits` unless `undo_commits` is set. `reversions.rs` compares whole files, `undone_lines.rs` the lines of someone else's commits.
