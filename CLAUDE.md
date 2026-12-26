# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

gitgud is a desktop Git GUI built for fast large-repo browsing, clean undo/redo, Unity workflows (Smart Merge, `.meta` guard, property merge, LFS locks, partial LFS, 3D/asset previews), and coding-agent proposals over CLI/MCP. Product spec: `docs/spec.md`; design verdicts: `docs/lab/decisions.md`; release channels: `docs/channels.md`.

## Stack

- Tauri 2 shell, Rust backend (`edition = "2024"`), SvelteKit frontend (Svelte 5 runes, `adapter-static`), pnpm.
- **Reads** (status, log, commit graph, diff, blame): `gix` (gitoxide), in-process.
- **Writes and network** (commit, fetch, push, rebase, merge, stash): spawn the `git` CLI so hooks, credential helpers, SSH, signing, and config match the terminal.
- Git binary selection (`git_choice.rs`): `Auto` (default: system `git` >= 2.45.2, else bundled MinGit + `git-lfs` in `src-tauri/resources/git/`), `System`, `Embedded`, or `Custom` (non-Auto modes never fall back). Saved in `%APPDATA%\com.happyrave.gitgud\git.json` (`GITGUD_GIT_SETTINGS` overrides; tests point it at nothing).
- Not `git2`/libgit2 (no hook support, C build, credential friction).

## Layout

```text
Cargo.toml              workspace root (dev opts deps at level 2; release LTO + strip)
crates/gitgud-git/      git reads and writes, op log, jobs, proposals, watcher, LFS (everything the CLI needs)
crates/gitgud-media/    image, texture, audio, video, font, and table decoding, disk cache (on gitgud-git)
crates/gitgud-unity/    Unity YAML, Smart Merge, 3D models, partial LFS (on gitgud-git and gitgud-media)
crates/gitgud-core/     sessions, library, clone, hosting; re-exports the three crates above (no Tauri dep)
crates/gitgud-cli/      CLI + stdio MCP server binary (`gitgud-cli`) for coding agents; depends on gitgud-git only
src-tauri/              thin Tauri shell
  src/lib.rs            app setup, blocking()/with_job_error(), specta builder, protocol mount
  src/commands/         git, jobs, keeper, lfs, library, media, merge, repo, ssh, tools, unity (+ mod.rs macros)
  src/protocol.rs       custom `gitgud://` protocol server on a dedicated bounded ProtocolPool
  src/updater.rs        Release / Dev channel updater commands
  src/bindings.rs       tauri-specta export test (`bindings_are_up_to_date`, collapses phased `_Serialize`/`_Deserialize` pairs)
  src/tests/            domain-split IPC tests (git, library, media, merge, repo, tools, unity_lfs)
src/                    SvelteKit app
  lib/api/*             typed wrappers over generated `lib/api/bindings.ts`
  lib/components/*      domain folders (chrome, compare, dialogs, history, jobs, lfs, library, merge, repo, settings, viewers, working)
  lib/dev/mock*.ts      exhaustive fake backend split by domain (`pnpm dev` + `/?mock`, `?mock=merge`, `?mock&agent`, `?mock&tabs=9`, `?mock&files=9000`)
  lib/repo/actions/*    domain action helpers (branching, proposals, staging, sync) behind `RepoActions`
  lib/<domain>/*        state and pure logic per domain (changes, graph, jobs, lfs, library, merge, model, plan, refs, repo, updates, viewers); never imports from components
  lib/test/fixtures.ts  shared fixtures (`mkOpened`, `repoState`, `job`, `mergeRow`, `modelMaterial`)
  lib/test/page.ts      shared page test harness for `src/routes/page.*.test.ts`
  routes/               app entry (+page.svelte) and domain-split route tests
e2e/                    Playwright tests attached to debug build over WebView2 CDP
site/                   standalone SvelteKit static website (own lockfile, GitHub Pages)
scripts/                release, dev-build, portable packaging, and bundled-git scripts
spikes/                 throwaway research code (not in workspace)
```

Logic belongs in the `crates/` libraries, in the lowest one that has what it needs; `src-tauri` uses them through `gitgud-core` and adapts them to commands (`session_cmd!`, `library_cmd!`, `blocking`), and Svelte only calls commands and renders.

## Architecture & Invariants

- **Session & shared helpers**: Open repos live in `session::Session` by id (`open_watched` starts the watcher, scans history and status side by side). `Session` methods live under `session/`, over `slot.rs` (locks, caches, cancel slots); per-feature caches live in `Repo::caches` (`CacheBag`). Shared helpers: `paths.rs`, `sync::lock`, `clock.rs`, `branches::{local_branches, ahead_behind}`, `RepoTab` (`$lib/repo/context.ts`), `fileName`/`repoName` (`$lib/text.ts`).
- **Writes & errors**: Writes run through `Session::write*` (one writer per repo, watcher paused, op logged, refreshed; write commands return refreshed `Opened` with `state`). `GitCli` passes paths via `--pathspec-from-file` on stdin under `--literal-pathspecs` and redacts URL credentials. Refusals are `Error::Refused`. `failure.rs` classifies git text once into `Failure` (`kind`); the UI (`errors.ts`) keys off `kind`, never message text. Long network runs use `with_job_error` (`JobError`) to attach the failing job id.
- **Op log & snapshots**: `oplog/` (`state.rs` captures, `restore.rs` undoes, `retention.rs` prunes) / `oplog_files.rs` store HEAD, local branch tips, merge/rebase/sequencer state, and deduplicated zstd-compressed `.git/index` copies in `.git/gitgud/oplog/` (no git process to record). Each action, undo and redo is written to `pending.json` before it starts (`pending.rs`); one gitgud died in is recorded as "… (interrupted)" on the next open or write. `oplog.lock` (`FileLock`) lets one process at a time into a log. Undo/redo hold `index.lock`, refuse on external HEAD/staged changes or locked work-tree files, and move refs in one `update-ref --stdin` transaction (two when a deleted ref blocks a new one, as `a` does `a/b`). Destructive actions (`write_destructive`) take scoped work-tree snapshots pinned under `refs/gitgud/snapshots` (`Snapshots::take_scoped`), refuse up front when another program holds one of their files, and are taken back whole when git stops halfway or leaves files behind while reporting success, as `git switch` and `git merge --abort` do (`OpLog::settle`, `half_done.rs`); steps that end in commit hooks use `record_continue`. New destructive actions go in `gitgud-core/tests/like_git.rs`, which compares each with plain git. Index copies drop the sizes of entries as recent as the index itself (`index_copy.rs`), so git rereads those files. Undo and rollback never move a branch another worktree is on (`branches_to_move`). `commit_with` and `approve_proposal` refuse a commit that takes back earlier commits (`Error::UndoesCommits`; `reversions.rs` compares whole files, `undone_lines.rs` the lines of someone else's commits) unless `undo_commits` is set; anything new that commits the index needs `commits_undone` too. Saved files must remain readable by older builds (only add optional fields; bump `version` for breaking changes so older builds refuse without overwriting).
- **Live refresh, graph & keeper**: `watch::RepoWatcher` watches root, non-ignored top-level folders, and `.git` HEAD/index/refs (debounced 100 ms, max 1 s), recording bounded dirty paths (`WatchDirty`, `MAX_PATCH_PATHS = 64`) for incremental status patching; `IgnoredDirs` hides ignored nested folders; `pause_refs` suppresses ref events during network ops. `graph::Layout` checkpoints lanes every 256 rows; `GraphOrder` (`Date` default / `Ancestor`) re-sorts in memory (`Topology::reorder`). Each open repo has a `Keeper` thread (`session/keeper.rs`) running background fetch (default 120 s; `GITGUD_FETCH_EVERY` in debug), LFS prefetch/locks, overlap radar, and partial-LFS follow only while shown, emitting `repo-news`.
- **Network & jobs**: `task.rs` parses `--progress`, tracks LFS via `GIT_LFS_PROGRESS`, and cancels via Windows Job Objects (killing grandchildren). `jobs/` tracks every network, clone, LFS, update, background, and write job (`PARALLEL_NETWORK = 3`, persisted to `jobs.json`). Staging 100+ paths prewarms blobs in one `git fast-import` pack (`prewarm.rs`).
- **Merge, rebase, history edits & compare**: `merge.rs` predicts with `merge-tree --write-tree --name-only` and chunks conflicts with `merge-file --diff3` using 31-char markers; preserves CRLF and non-UTF-8 bytes (`TextForm`). `MergeChain` (`merge_chain.rs`) batches rebase/plan predictions via `merge-tree --stdin` on git >= 2.49. History edits use `git rebase -i --onto` with `GIT_SEQUENCE_EDITOR` / `GIT_EDITOR` scripts so hooks run; graph previews splice ghost rows. Compare (`compare.rs`) diffs via gix without renames; `take_version` is a destructive undoable write.
- **Unity, 3D, media & partial LFS**: Smart Merge configures local `.git/config` + `.git/info/attributes` (never `.gitattributes`). `unity_merge/` performs 3-way YAML merge only when its tree round-trips byte-for-byte and no fileID repeats. Read YAML with `load_yaml` (`yaml_load.rs`: depth limit, no aliases), never `YamlLoader::load_from_str`, which overflows the stack on deep nesting. Heavy image/3D decodes hold one of 4–8 `preview_permit` slots; `DiskCache` (`.git/gitgud/cache/`, 1 GB LRU, keyed by `APP_VERSION`) caches commit model infos, shrunk/BC textures, and packed geometry; in-memory `SHRUNK` (256 MB) is keyed per repo so clearing one repo doesn't evict others. `patches/three@0.187.0.patch` patches `FBXLoader.js` (guarded by `src/lib/model/fbxLoader.test.ts`). `partial_lfs/` writes `.git/gitgud/lfs-include.config` (`include.path`); auto-downloads stay under `ASK_ABOVE` (500 MiB; `GITGUD_LFS_ASK_ABOVE` in debug).
- **Agent proposals & CLI/MCP**: `proposals/` builds isolated commits via temp `GIT_INDEX_FILE` under `refs/gitgud/proposals/<id>` + `.git/gitgud/proposals/<id>.json`. `gitgud-cli` exposes read/proposal/lock tools only (never commit/checkout/merge/rebase/push); MCP runs each tool call on its own thread.
- **Frontend conventions**: Svelte 5 runes only (`$state`, `$derived`, `$effect`, `$props`). Repo tab components reach shared state via `repoTab()` / `getRepoTab()` (`$lib/repo/context.ts`). `RepoSession.present` drops stale reads (`read` counter); `presentRefs` skips worktree scans for ref-only ops; `extrasRevision` debounces slower panel reads (250 ms) on the active tab only. `revisionFilterFor` is pruned via `forgetRevisionFilter` when a repo session closes. Styling uses `src/app.css` tokens, `:root[data-theme="dark"]`, `--z-*` layers, shared button classes (`.pri`/`.bad`/`.outline`/`.ghost`/`.chip`/`.link`/`.bare`, `.run`, `.seg`, `@layer press` ripples), `.cut` (one ellipsized line), `src/styles/viewers.css`, `src/styles/tuck.css` (`.tuck` + `.tucked`: a bar's piece folding away; `.drawered` in `app.css`: a narrow window's sidebar), and SVG `<Icon>` on an 11 px grid. State a component would otherwise hold lives in a class in `lib/`, given its props as getters: `OpenTabs`, `Library`, `Activities`, `WorkingSelection`, `PropertyTable`, `PartialDownloads`; the component renders it. An effect that reads returns `whileFresh(...)` (`whileFreshAfter` to wait for a pause), so an old answer never shows. A new preference is one line in `STORED` (`prefs.svelte.ts`). Shared shells: `ModalShell`, `ViewerFrame`, `PaneGuard`, `Splitter`, `Seg`, `RowList` (file rows, drawn as they scroll near), `PickList` (a field's list worked by the arrows), `Transport` and `CaptionParts` (viewers), `dismissOnOutside`, `anyModalOpen()`, `LayoutMorph`, `FileDiffPane`. `tauri-plugin-window-state` is disabled when `GITGUD_LIBRARY` is set.
- **Window & processes**: Release builds run once (`tauri-plugin-single-instance`; a second start shows the first window). Debug builds and `GITGUD_LIBRARY` runs may sit beside one, so `LibraryStore` rereads a `library.json` another gitgud saved. Closing waits for a write under way (`closing.rs`); a second close doesn't.
- **Releases & website**: Release reads `releases/latest/download/latest.json`; Dev reads `channel-dev` prerelease (`X.Y.Z-dev.N` via `GITGUD_VERSION`). Notes live in `docs/changelog/` (`virtual:changelog`). Local packaging must run outside the Claude app MSIX sandbox (stale NSIS cache in virtualized `%LOCALAPPDATA%`). `site/` builds independently; screenshots come from `e2e/site-shots.ts`.

## Commands

```bash
pnpm install
pnpm tauri dev                      # run the app
pnpm tauri build                    # release build
cargo test --workspace
cargo test -p gitgud-core <name>    # single Rust test
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
pnpm check                          # svelte-check
pnpm vitest run                     # shuffled; `--sequence.seed <n>` repeats an order
pnpm vitest run <file> -t "<name>"  # single frontend test
pnpm coverage                       # vitest against the coverage floor in vite.config.ts
pnpm e2e                            # debug build, then e2e/*.test.ts against the real window
pnpm e2e:run                        # the same without building first
pnpm dev-build --local | --remote   # Dev build from dev (--dry-run: preflight only)
pnpm release 0.10.0                 # on dev: notes, bump, commit, PR into main (--dry-run: preflight only)
pnpm dev                            # then /?mock or /?mock=merge in a browser
cd site; pnpm install --ignore-workspace; pnpm dev   # website on :5180
node e2e/site-shots.ts [name...]    # website screenshots from debug build
```

## Testing

- **Library crates (`crates/`)**: Unit tests sit in each crate, integration tests in `gitgud-core/tests`. Real `git` in temp dirs via `testing::TestRepo` and its `cli`/`paths`/`read`/`rev`/`head`/`subjects` helpers (feature `test-util`, fake clock for deterministic orders); `TestRepo::copy_of` a prepared repo costs far less than running its git commands per case. Test binaries see only `gitgud-git/testing.gitconfig`, never the machine's git config or gitgud's saved git choice (`isolate_git_config`). LFS files as recent as the index go through `git-lfs` on every status: date the index after them (`settle` in `partial_lfs.rs`). Check gix reads against CLI oracles (`cli_status()`, `cli_topo()`, `git diff`). Use `proptest` for pure algorithms (keep regression files committed). Use `ext::sh <script>` (`protocol.ext.allow=always`) for hanging-remote cancel tests.
- **Commands (`src-tauri`)**: Real IPC path via `tauri::test` (`Ipc` in `src-tauri/src/tests/mod.rs`). Commands are `async`; long work uses `blocking`. `build.rs` links the Windows manifest for all targets.
- **Frontend (vitest + jsdom)**: Tests run in a new random order each time (the run prints its seed); `setup.ts` resets prefs, storage and timers after each and fails one that called `console.error` or an unmocked command. `mockCommands` (`$lib/test/ipc.ts`) rejects unmocked commands — add every new command (incl. plugin commands) to `Commands` in `$lib/api/client.ts`. `app()` (`$lib/test/page.ts`) answers reads only, so a test names each write it expects; `fakeRepoTab()` throws on state no test gave a value. Shared page setup lives in `$lib/test/page.ts`, the settings window's reads in `$lib/test/settings.ts` (`SETTINGS`); use `fakeRepoTab()` (`$lib/test/repoTab.svelte`) for context components and `mountLive` (`$lib/test/liveProps.svelte.ts`) for single-prop reactivity tests.
- **E2E (`e2e/`)**: `launchApp(env)` drives `target/debug/gitgud.exe` with an isolated `GITGUD_LIBRARY`, git config and `GITGUD_OPEN`. Four files run at a time, each window on a DevTools port of its own; a failed test leaves a screenshot in `e2e/out/failed/`. Windows only; `e2e.yml` runs them nightly on `dev`. `unity.ts` writes Unity YAML boxes. Screenshots go to `e2e/out/` (ignored).
- **CI**: `rust-toolchain.toml` pins the compiler for every machine; raise it on purpose. Coverage has a floor that only goes up: `vite.config.ts` (`pnpm coverage` rewrites it when a run does better; commit that) and `--fail-under-lines` in `e2e.yml` for Rust, nightly. `checks` in `ci.yml` is the status `main` requires.
