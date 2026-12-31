# 02 — Git Engine & OpLog

`crates/gitgud-git` provides every Git primitive used by both the desktop app and `gitgud-cli`.

## Hybrid Read/Write Strategy

| Path | Engine | Why |
|---|---|---|
| Status, log, graph, diff, blame, rev walks, attributes, config reads | `gix` (`0.91`) in-process | Zero process-spawn overhead on Windows; direct pack/commit-graph access |
| Commit, stage, unstage, fetch, pull, push, merge, rebase, cherry-pick, revert, stash, LFS | `git` / `git-lfs` CLI via `GitCli` | Exact fidelity with user hooks, signing, credential helpers, SSH, and config |

- **Git binary resolution (`git.rs`, `git_choice.rs`):** Supports `Auto` (system `git` >= `2.45.2`, else bundled MinGit), `System`, `Embedded`, and `Custom`. `git::locate_cached()` caches `(GitChoice, GitInfo)` so repeated fallback checks avoid spawning `git --version`.
- **Locale & errors (`cli.rs`, `failure.rs`):** Every `git` invocation sets `LC_MESSAGES=C` and `LANGUAGE=C` so `failure.rs` classifies Git errors reliably into typed `Failure` variants (`kind`). The frontend (`src/lib/errors.ts`) switches on `kind`, never message text.
- **Argument & path safety:** Paths pass via `--pathspec-from-file=-` on stdin with `--literal-pathspecs` and NUL termination. Option-bearing refs use `--end-of-options` / `--`.
- **Bulk staging (`prewarm.rs`):** Staging >= 100 non-LFS paths (`<= 4 MiB`) streams their git-converted blobs into one pack via `git fast-import --quiet` before `git add`, avoiding thousands of Windows loose-object file creates. Workers share one `repo.cached_index()` instead of re-parsing `.git/index` per thread. Snapshots of many files get the same head start (`prewarm::head_start`).
- **Index comparisons (`index_diff.rs`):** One merge-walk over two sorted indexes finds the paths staged differently, for the op log and for a status patched after a write (`Repo::restaged_since`).

## Caching & Bounded Reads

### `CacheBag` (`cache_bag.rs`)

Each `Repo` holds a type-indexed `CacheBag` with two retention semantics:

- `get::<T>()`: Cleared on repo config/index/ref reloads.
- `get_carry::<T>(unity)`: Survives unrelated config reloads and tracks its own content key. Used by `OplogOnlyLfsCache`, `Counted` (`change_stats.rs`), `OverlapCache` (`overlap.rs`), and `StacksCache` (`stacks.rs`).

`change_stats` and `overlap` clone cached maps before fallible calls and swap back only on `Ok`, so transient errors never wipe valid caches. `change_stats` also skips untracked LFS files.

### Bounded Diff & Reversion Reads (`diff.rs`, `worktree.rs`, `compare.rs`, `overlap.rs`, `reversions.rs`)

- `DiffBlob::{Bytes(Vec<u8>), TooBig(u64)}` checks `gix.find_header(id)?.size()` against `MAX_DIFF_BYTES` (`2 MiB`) before allocating blob contents.
- Work-tree files check `symlink_metadata().len()` and sniff the first `8000` bytes for NUL before loading full buffers or spawning `git merge-file`.
- LFS pointers are always `<= 1024` bytes, so oversized objects are guaranteed non-LFS (hydrated LFS work-tree files are still exempted when comparing against an LFS pointer index entry).
- `undone_lines::PreparedStaged` normalizes `head`/`staged` line endings and computes `hunks(&head, &staged)` once per staged file across all candidate commits.

## CSR Commit Graph (`graph/topology.rs`, `graph/layout.rs`)

```mermaid
flowchart LR
    Refs["Refs + Stashes + Proposals"] --> Refresh["Topology::refresh()"]
    Refresh -->|"same refs/stashes/proposals/wip/order"| Unchanged["Unchanged"]
    Refresh -->|"same commits, labels moved"| Labels["LabelsOnly"]
    Refresh -->|"<= MAX_INCREMENTAL new commits"| Inc["Incremental splice"]
    Refresh -->|"wip toggle only"| WipFast["Update top WIP row"]
    Refresh -->|"history rewrite / shallow change"| Full["Full rev walk"]
    Labels --> Layout["graph::Layout (checkpoints every 256 rows)"]
    Inc --> Layout
    WipFast --> Layout
    Full --> Layout
```

- **Compact CSR storage:** `History` stores flat `ids`, `parent_start`, `parents`, `times`, and `index_of`. Reordering between `GraphOrder::Date` and `GraphOrder::Ancestor` re-sorts in memory without re-walking.
- **Proposal tracking:** `proposal_refs` stores `(proposal_id, ObjectId)` pairs so replacing a proposal with another pointing to the same commit OID still invalidates the graph.
- **Lane checkpointing:** `graph::Layout` computes lane geometry incrementally and checkpoints every `256` rows for instant random scrolling.

## Crash-Safe OpLog (`oplog/`)

Every mutating action is recorded in `.git/gitgud/oplog/` (`log.json` + zstd-compressed index copies + per-entry path lists):

```mermaid
sequenceDiagram
    participant S as Session::write*
    participant O as OpLog
    participant Git as git CLI / Worktree
    participant Ref as refs/gitgud/snapshots/*

    S->>O: begin_step (write pending.json)
    O->>Ref: take_scoped snapshot (destructive ops only)
    O->>Git: execute command
    alt command succeeded
        O->>O: capture after state, save log.json, clear pending.json
    else command failed / interrupted
        O->>O: unknown_to_git() + restore/roll back or recover on next start
    end
```

- **Worktree-safe snapshots:** Each worktree writes snapshots under its own ref (`snapshot_ref_for_dir`), while retaining a fallback scan of legacy `log.json` files for unmigrated worktrees.
- **Atomic index & merge-state restore (`oplog/restore.rs`, `oplog/state.rs`):** `IndexLock` holds `.git/index.lock` with sentinel `b"gitgud"` until `Drop` unlinks it, replacing `.git/index` via a sibling temp file + `rename_with_retry`. Merge directories (`rebase-merge`, `rebase-apply`, `sequencer`) swap atomically (`dir -> old`, `tmp -> dir`).
- **Crash recovery (`oplog/pending.rs`):** `PendingStep` + `PendingFile` allow interrupted undo/redo to recover cleanly while preserving the redo stack of previously undone entries.
- **Drift checks (`oplog/drift.rs`):** `step_and_save` checks drift before compressing the index, and `TreeCache` caches opened `gix::Tree` objects across repeated path lookups inside `restore_files` and `ensure_reaches`.
- **Retention (`oplog/retention.rs`):** Retains >= `2000` entries or `30` days (capped at `500 MiB`, always keeping newest `50`). `prune_now` drops `oplog.lock` before spawning `git gc --auto`.
