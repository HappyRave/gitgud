# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

gitgud is a desktop Git GUI. The repo was wiped on 2026-11-21 for a fresh start; the earlier
prototype is still in git history (`5f1257d` and before). Built so far: locating the system git;
multi-repo workspace with always-first Library tab (`library.rs`), nested folders, drag-and-drop organization, smart filters (`Uncommitted` / `Not pushed` / `Locks I hold` / `Unity projects` / `Missing on disk`), local-only visible-row status refresh (`Session::library_summaries`: a repo open in a tab gives the status it has, the others are opened and scanned) + `Fetch visible`, folder scanner (`ScanFolderDialog`) and folder Rescan… (right-click a Library folder: `LibraryStore::rescan_folder` scans the deepest disk folder its repos share, lists the ones gone from disk, `apply_scan` adds / removes in one undo step; emptied folders stay), an empty Library listing the repos already on this PC, ticked to add (`find_repos.rs`: the usual folders and Sourcetree's list; under `GITGUD_LIBRARY` only beside that file; `EmptyLibrary.svelte`), a Library file that can't be read left as it is and said so (`LibraryStore::open`, `library_reveal`), its backup written by a run's first save only and the open tabs saved 500 ms after they change or at exit (`LibraryStore::flush`), `git clone --progress` with `core.longpaths`, LFS files skipped by the checkout then fetched with the pull's meter (`fetch_lfs`) and `git lfs checkout` (`clone.rs`, `CloneDialog`; the clone lives in `cloneTask` (`$lib/clone.svelte.ts`), so closing the dialog hides it and the Library strip shows it; a pasted `git clone <url>` becomes its URL, and the dialog lists your GitHub / Bitbucket Cloud repos, searched from the URL field), Library undo/redo (`Ctrl+Z`/`Ctrl+Y`), open repo tabs (`TabBar`, which is also the window's title bar: `decorations: false`, empty space drags, `WindowControls` on the right; tabs never shrink: `fitTabs` (`$lib/tabFit.ts`) turns the Repos / Commands hint buttons into icon + key, then folds the last tabs whole into "+N", keeping the selected one, and on a resize unfolds only with `UNFOLD_SLACK` (24 px) to spare; past that (R16) it sheds New tab, the selected tab's ×, the chip's chevron (`shed` 1–3), then cuts the selected tab's name (`nameMax`, ≥ `MIN_NAME`), each `.shed` clip closing around content that keeps its width; a folding tab's `.fold` clip closes to 0 under the sliding chip (R5 M2, `interpolate-size`), the count rolls, the hints cross-fade; `?mock&tabs=9` opens nine tabs in the browser mock; `Ctrl+P` `QuickSwitch`, `Ctrl+Tab`/`Ctrl+Shift+Tab`, `Ctrl+W`, session tab restore) or `GITGUD_OPEN=<path>` at launch; the commit graph in the centre
(date order by default, ancestor (topo) order from the History header's Date | Ancestor toggle, one
global choice; lanes laid out in Rust, canvas lane column, rows fetched on scroll, WIP row on top);
a side pane with the working copy (file and hunk stage / unstage, working-copy diffs, commit box with `⋯` options for amend / `--signoff` / `--no-verify`, its summary and details two fields over one text (`$lib/commitText.ts`), counted past 72, its height from its own splitter (`prefs.panes.commitHeight`); with nothing to commit, `CleanPanel` in the lists' place (Push / Pull / Publish / Amend last commit); a file opened wide (double-click, or ⤢ in its bar) puts its diff over the lists, Esc goes back; its typed message is kept per repo while another detail shows, and Up / Down on the first / last line walk messages committed in gitgud like a terminal, from every repo or this repo's per Settings › Commit messages (`$lib/commitMessages.ts`, `prefs.commitHistory`))
or, when a commit row or stash is selected, its message, files and text diff (`CommitDetail` / `StashDetail`); the side pane keeps fixed slots (R13-B: Staged pane, Changes pane, diff, `StatusLane`, commit box; heights only from the splitters, `$lib/inspector.ts`: the Staged / Changes line trades height with Changes, then the diff (`moveStagedLine`); notices go to the lane, never into the flow; the commit view's card and file list have their own height (`prefs.panes.commitListsHeight`), its diff takes the rest down to one row of the commit's actions); live refresh on
outside changes; the op log with Ctrl+Z / Ctrl+Y for every local write; discard of files and hunks,
undoable through work-tree snapshots; the op-log panel (Ctrl+3, from the R1 state 6 mock:
Undo / Restore per entry, "Restore these files" for discards); a sidebar from the R1-A mock
(branches in folders with ↑↓ against upstream + `+` / create / rename (`F2`) / delete (`Del`, undoable) / set upstream / checkout remote, remotes, stashes section, op-log entry; double-click checks a
branch out, undoable); double-click a commit in the history (or right-click › Check out) to check it out
(`Repo::checkout_options`: a local branch on it, else each remote branch's local one — switched to,
fast-forwarded when only behind, created when missing — else, or when that local branch has its own
commits, a detached HEAD; several ways → a menu; undoable); fetch, pull (`pull.rebase` / `pull.ff` / divergence strategy dialog), and push (`--force-with-lease`, `--set-upstream`, Done-panel Force-push) with progress and cancel; open / create PR links in browser (GitHub and Bitbucket Cloud URL formats); detached HEAD banner with "Create branch…"; merge (right-click a branch, or a commit in the history: its branches, else the commit id → dialog with
conflict prediction; a stopped merge shows the R4-A banner and conflict view: list by kind,
three-column text merge with an arrow per hunk and "use both", pick-a-side for binaries and
one-sided deletes, summary with the prefilled message; every pick, abort and the commit undoable);
rebase onto a branch (same menu → dialog predicting each step; a stopped step shows the R1 state 1
banner with Continue / Skip commit / Abort over the same conflict view; every step undoable);
cherry-pick and revert commit with conflict prediction and stopped `SequencerBanner` + conflict resolution;
reset branch (soft / mixed / hard, undoable); stash save / apply / pop / drop with dashed graph rows;
the image diff (side by side / swipe / onion) for binary images in staging, commits and the
conflict side picker; the R2-A history plan (Shift+E or right-click a commit → plan in the
inspector, P/R/E/S/F/D, Alt+↑↓ or drag, fixup!/squash! applied on open, onto chip, "Update
dependent branches", per-step prediction with "Show the conflict" / "Keep the old base" / "Start
anyway", dashed after rows over faded commits in the graph, Done panel; an Edit stop keeps the
normal layout under the R1 banner) and the single-commit quick edits (R on the tip renames inline,
R on an older commit opens the plan, F / D apply at once, all undoable); Ctrl+F find in the history (whole message, author, hash prefix, ref name at once, then changed file paths
against the first parent: `Session::find_in_files`, paths cached per commit in `Repo::changed_paths`, every commit a search asked about kept, a newer search cancelling the older; the message index outlives a refresh that only moved labels; a rebuilt
graph re-searches without revealing; marks per `docs/lab/findhits.html` B, ticks on the scrollbar; `graph_row_of`
finds a commit's row; the field grows into the header with the count inside and the header sheds pieces while find
is open, `findFolds` in `HistoryHeader.svelte`, per `docs/lab/findbar.html` V1; an open commit selects its first file matching
the query); the
working-copy keys of spec §5 plus Ctrl+2 / F6 / Ctrl+C / Ctrl+Shift+L / Ctrl+Shift+P / Ctrl+B; the ultrawide inspector
split (≥ 2400 px); the strip's upstream / last-fetch line and, on its right, R8's app stats (CPU trace, RAM, cache popover with Clear). Styling follows the lab
mocks (tokens in `src/app.css`, `:root[data-theme="dark"]`, `--z-*` stacking tokens, and shared viewer chrome in `src/styles/viewers.css`); buttons are plain `<button>`s styled by `app.css`: sizes base 24 / `sm` / `xs` / `xxs`, variants `pri` / `bad` / `outline` / `on` / `ghost` (+ `icon`) / `chip` / `link` / `bare`, `.it` for list rows, a label with its count or key hint (`.ab`, `.k`) goes in a `.run` (one baseline, as tall as the label; never change a button's own `align-items`, never nudge a piece by px; `e2e/centring.test.ts` measures counts and keys against the label's baseline, on the repo states of `e2e/states.ts`: unpublished, diverged, a dialog), any button in a `.seg` is a segment (`docs/lab/buttons.html`); the text-tag classes `.pill` / `.tbtn` / `.mono` on a button keep the type it inherits, and the global `.chip` tag rules skip buttons; use these before writing local button CSS; every button answers a press (`$lib/press.ts`, installed by `+page.svelte`, per `docs/lab/press.html` BR2): a ripple from the press point in its text colour (a circle around icon-only `.ghost` / `.bare` buttons; `.ripple` hosts come and go) and, while `PRESS_SINK` is on, a one-device-pixel sink (`@layer press` in `app.css`, which also makes buttons `position: relative`, so any component's own rule wins); labels sit on their box's centre in whole device pixels (decisions.md, Icons 2026-12-10): `src/build/deviceLines.ts` (PostCSS, in `vite.config.ts`) rewrites every `font` / `line-height` to set `--lh` and round it against `--dpx` (and clears `--lh` after an `all:` reset) (one device px, set by `$lib/screenScale.svelte.ts`, which also runs `fitButtons`), and rounds literal px box sizes; the shared sizes (buttons, banner buttons, `.grp`) take `--btn*-h / -pt / -pb / -mb` from `$lib/buttonFit` (a box of the wrong parity drawn 1 px short, the pixel given back as margin); a box with its own height and a label gets `{@attach capFit(nominal)}` (`within` for one centred in a row or bar, so it lands on whole device pixels: at a half pixel its icon and its text round apart), a list of `.it`-style rows `capFitRows` (`--fit-h / -pt / -pb`), a framed group centred off-grid `snapTop` (`$lib/capFit`); the lane colours are the mock's, never given a
design round. Icons are SVG on an 11 px grid (`$lib/icons.ts`, `<Icon name>`), never font glyphs, refitted per screen scale (`docs/lab/icon-fit.html`, Max 2026-12-10): `$lib/iconFit.ts` snaps each icon to device pixels (stroke `strokeFor(scale)`, round ends, drawn as filled outlines from `$lib/iconOutline.ts`; slanted fill corners stay exact, filled rectangles keep one size with only their centre snapped (`fitBlocks`), knobs and rings on a stroke line straddle it evenly (`onLine`); `docs/lab/gear.html`; a part with `tone: "on"` is drawn in `--icon-on`, as the tick box `boxOff` / `boxOn` / `boxPart` is), `$lib/iconPlace.ts` picks the fit whose ink centre lands on the label's capitals (a lone "−" of the wrong parity stays half a pixel off), `$lib/textLine.ts` measures the parent's line box and cap height, `$lib/screenScale.svelte.ts` re-fits on a scale change; `<Icon>` is a span as tall as its parent's line with the SVG placed from the baseline (`free` for a turning chevron); `e2e/icons.test.ts` checks it from pixels at 100–200 %;
text that arrives as data with glyphs in it (key hints, ahead / behind, ghost-row tags) renders
through `GlyphText.svelte`. Landed in M1–M6: command palette (`Ctrl+K`), shortcut sheet (`?`), line staging, syntax+intraline diff, plain-English error banner, settings modal, Unity Smart Merge / `.meta` guard / LFS locks / TGA+PSD previews, tags, file history & blame, op-log pruning + outside reflog recovery, commit-graph optimization, Unity YAML structural prefab/scene diff, R9 merge by property (R4-A's table showing every change; LFS Unity YAML offered from the side picker; 3D result pane built on demand), post-merge integrity check, Unity repo setup, agent proposals (CLI / MCP / review inbox / ghost graph rows), stacked branches with `--update-refs` restack & per-level PR links, quick-edit force-push offer, LFS cache prune, AI commit message drafting, coding agent setup in Settings, faded "still on origin" commits after rewrites, the commit-graph kept up to date in the background on every repo (`Session::keep_commit_graph`: written on open, `--split` top-up whenever a refresh rebuilds the graph, one writer per repo folder), manual index refresh, local latency diagnostics, linked agent worktrees -> proposals, R5 UI polish & `docs/lab/polish.html` preview, WebView2 browser accelerator disablement, window position / size / maximized restored (`tauri-plugin-window-state`, off under `GITGUD_LIBRARY` so e2e keeps the default size), custom level-dots app icon, bundled MinGit (`2.56.1.windows.2`) + `git-lfs` (`3.8.1`) fallback (`git.rs` / `cli.rs`), Windows NSIS + portable packaging (`pnpm package` / `pnpm package:portable` / `scripts/package-portable.ps1` / `src-tauri/tauri.bundle.conf.json` / `src-tauri/windows/hooks.nsh` registering `$INSTDIR` + `gitgud-cli`), in-app updater (startup + Settings check, skip / install and restart) with R22's Release / Dev channels, dev chip and What's new tab, snapshot pruning in `OpLog::prune_now` / `Snapshots::sync_kept`, `O2`/`O6`/`O7` agent ergonomics (`stable_hunk_id_at`, `proposal_wait` / `--wait`, `agent hook` / `agent setup --with-hooks`), fast PNG checksums + TGA/PSD/150-repo/complex-Unity stress tests, M1–M9 E2E specs isolated via `GITGUD_LIBRARY`, `Graph.svelte` virtualized ARIA + reactive DPR/`ResizeObserver`, LFS-only op-log storage & reclaimable prune preview, Settings opt-in Claude Stop hook toggle (`agent_setup` `withHooks`), strict hunk-ID + release-gated bundled-Git guards, draggable/persisted panel splitters (`Splitter` / `prefs.panes`), `OpLogPanel` `Close` + Sidebar `Working copy` toggle, `Ctrl`/`Shift`-click multi-select staging (`WorkingCopy` / `StatusList`; on a tree folder it picks every file inside and opens its folds, `applyFolderClick`), R20 many changed files (List | Tree | Ticks views, path filter with type chips, +/− per file and folder, line-endings-only tag), expanded texture viewer (DDS/EXR/HDR/TIFF/16-bit PSD decode, channels/zoom/pixelated/diff heatmap, `<= 25 MiB` LFS auto-fetch + `lfs_fetch_object`), LFS pointer `BinaryMeta` cards (`LfsBinaryCard`), and embedded asset+LFS conflict inspector (`SidePick`), 3D model preview (R6: Studio look with a Textured / Changes tint toggle, side by side / swipe / onion, synced animation; FBX / OBJ / glTF / GLB, prefabs with nested prefabs and variants, `.asset` meshes, Animator / `.anim` clips; `ModelViewer` in working copy, commits and the conflict side picker, prefabs open in 3D first with a 3D | Structure switch), Settings › Caches (Unity references, 3D models, commit graph, LFS objects: where, size, Clear / Rebuild / Prune), R7 file previews so far: viewer routing with Visual | Structure | Source the font viewer (specimen, glyph grid, metrics), the `.mat` viewer (ball + changed properties, "Your mesh"), audio (stacked lanes + A/B, loudness), data tables (CSV / JSON / ScriptableObject grid with cell diff), PDF (pages + changed-page rail), video (synced players, frame step, frame-difference scan), sprite sheets (slices over the texture) and sprite atlases (packables table), animation curves (curve editor + 3D), Unity scenes in 3D (Merged mode, Changed only, filterable change list), Unity Terrain in scenes (heightmap + baked painted layers, from the binary TerrainData), R10 partial LFS download (only what the chosen scenes use; Ctrl+K › LFS downloads, and the clone dialog), R17 shapes always + following the scenes on every HEAD move / edit / scene opened in Unity, R18 pack shelf with Lean / Auto / All per pack and clay pictures, R11 overlap radar (files you changed that also changed on the upstream: row marks, strip count, commit-box line, a heads-up for files that won't merge, Windows notification in the background; active tab fetches every 2 min), R12 compare view (any two of branch / tag / commit / stash / working copy, "What B brings" or "Snapshot difference", commits per side, folder tree, the usual viewers, "Take B's version"; Ctrl+K, branch / tag / commit menus, Ctrl+click a second row), two or more files compared side by side (Ctrl / Shift-click them in the working copy or a commit's / stash's file list, right-click › Compare N files; the first picked against a picker of the rest, in the diff's place until one file is selected again: `FileCompare.svelte`, `$lib/compare/files.ts`; `ModelSide.path` gives a viewer side its own file; `canCompare` in `$lib/viewers/route.ts` allows images and the viewers that open each side on its own (3D, material, audio, video, PDF, font), not text; in 3D `compare(.., pairRoots)` pairs the two files' top objects whatever their names), Show in Explorer / Open terminal / Open in editor / Copy path (Library row, repo tab, Ctrl+K, right-click on working-copy, commit and compare file rows; Settings › Terminal & editor), Settings › Remotes (edit / add / rename / remove remotes, push URL, one-click HTTPS ⇄ SSH), Settings › SSH (git's ssh client and agent, `.ssh` keys with fingerprint / passphrase / Copy public key, per-host Test / "Try each key" / "Use for <host>" into `~/.ssh/config`, new host keys shown before trusting, ed25519 key generation), a Copy menu on right-click over selected text, R14 small windows (minimum 340 × 240; `bodyLayout` in `$lib/windowFit.ts`: below 760 px the sidebar is a drawer (☰ in the toolbar, `Ctrl+Shift+B`), below 600 px a window ≥ 400 px tall stacks history over the inspector (`prefs.panes.stackHistoryHeight`), a shorter one shows one pane with a History | Changes switch (a row click or Enter opens Details, Esc goes back); `foldsDiff`: stacked or < 560 px tall, the working copy's diff opens over its lists on a file click; the rest folds in CSS: toolbar labels < 820 px, ⋯ menu < 480 px, history columns and Library columns by container width, title bar < 560 px (`fitTabs`' `hidden` also drops the hints whenever the selected tab can't fit beside them), commit box one line < 440 px tall, strip floating < 480 px tall; `e2e/narrow.test.ts`), R15 resize motion (every threshold above
holds 24 px of slack (`Hold` in `$lib/motion.ts`, `settleLayout`) and eases in 260 ms: panes glide
between layouts through `LayoutMorph` (`$lib/layoutMorph.ts`, `morphOnChange.svelte.ts`: absolute
boxes from `[data-morph]` CSS vars, targets re-measured each frame), folding pieces close up with
the `foldX` transition, columns ease their grid tracks; window size is read via `$lib/windowSize.svelte.ts`;
reduced motion snaps). Not yet: history edits over merge commits or the root commit (refused for now, Max 2026-11-22).
Update this file as pieces land.

The approved product spec is `docs/spec.md` (2026-11-21); design verdicts are in `docs/lab/decisions.md`.

## Stack

- Tauri 2 shell, Rust backend, SvelteKit frontend (Svelte 5, `adapter-static`), pnpm.
- Git access is split by kind of operation:
  - **Reads** (status, log, commit graph, diff, blame): the `gix` crate (gitoxide), in-process.
  - **Writes and network** (commit, fetch, push, rebase, merge, stash): spawn the `git` CLI, so
    hooks, credential helpers, SSH, signing and user config behave exactly as in a terminal.
    Which git runs is Settings › Git's `GitChoice` (`git_choice.rs`): Auto (default: the system
    `git` when it is ≥ 2.45.2, else bundled MinGit (`2.56.1.windows.2`) + `git-lfs` (`3.8.1`) in
    `src-tauri/resources/git/`), System, Embedded or Custom path; the non-Auto modes never fall
    back. Saved in `%APPDATA%\com.happyrave.gitgud\git.json` (`GITGUD_GIT_SETTINGS` overrides) and
    read by `git::locate()`, so the CLI / MCP server follow it too. Core tests read that file as
    well: a broken Custom choice breaks them.
  - Not `git2`/libgit2: no hook support, C build, credential friction.

## Layout

```
Cargo.toml              workspace root
crates/gitgud-core/     all git logic, plain Rust, no Tauri dependency
crates/gitgud-cli/      CLI + stdio MCP server binary (`gitgud`) for coding agents
src-tauri/              thin Tauri layer: #[tauri::command]s in commands/{repo,diff,history,remote,merge,unity,lfs,library,settings}.rs (re-exported from commands/mod.rs) calling gitgud-core
src/                    SvelteKit app; lib/api/* wraps invoke() by domain (re-exported from lib/api.ts);
                        lib/dev/mock.ts is a fake backend for `pnpm dev` + `/?mock` (or `?mock=merge`)
e2e/                    real-app tests: Playwright attached to the debug build over WebView2 CDP
site/                   the website (SvelteKit static, GitHub Pages), its own package and lockfile
spikes/                 throwaway research code, not in the workspace
package.json
```

Logic belongs in `gitgud-core`; `src-tauri` only adapts it to commands, and the Svelte side only
calls commands and renders. Core stays testable without compiling the webview.

Open repos live in `session::Session` (Tauri managed state), by id: `open_repo` (`Session::open_watched`)
starts the watcher, then walks the history and scans the status side by side, once (the scan is kept for
the first state read), and later commands (`repo_status`, `graph_rows`, ...) take the id. The graph keeps topology
plus lane checkpoints every 256 rows (`graph::Layout`), so any window of rows is laid out by
replaying at most 255 rows (spike 4.3). `Session`'s methods live in `session/`, one file per domain
(`write`, `status`, `network`, `history`, `branches`, `merge`, `changes`, `lfs`, `previews`, ...), over
`slot.rs` (an open repo's locks, caches and wakes). Shared helpers, so they aren't written twice:
`paths.rs` (same folder, inside the repo, safe to write), `sync::lock` (a poisoned mutex still opens),
`clock.rs`, `branches::{local_branches, ahead_behind}`, and `fileName` / `repoName` in `$lib/text.ts`.

- **Writes** go through `Session::write(id, action, op)`: one writer per repo, watcher paused, the
  op recorded in the op log as `action`, then `Session::refresh` (`write_with` when the op names its
  action itself). Ops use `cli::GitCli` (paths via
  `--pathspec-from-file` on stdin under `--literal-pathspecs`; git's own message is the error, with embedded HTTP(S) URL credentials redacted).
  Write commands return the refreshed `Opened`, its `state` (the `repo_state` read) included. User-facing
  refusals are `Error::Refused`.
- **Errors** (`failure.rs`, `$lib/failure.ts`): `Error` crosses IPC as `{ kind, message, … }` (`Failure`:
  `notFullyMerged`, `editsInTheWay { files }`, `unreachable { host }`, `cancelled`, ...); git's words are
  read in one place, `of_text`. `call` rejects with the `Failure` class, and the UI goes by `kind`,
  never by the text: `errors.ts` holds the plain-English explanations, keyed by it. A network command
  runs through `with_progress` (`src-tauri/src/lib.rs`), whose `JobError` adds the failed job's id
  (`Failure.job`), so Show log opens that job.
- **Keeper** (`session/keeper.rs`, `commands/keeper.rs`): each open repo has one thread that works only
  while its tab is the one shown (`show_repo` / `hide_repo`): the background fetch every 2 min, then the
  LFS prefetch; the LFS locks; the overlap radar 1.5 s after refreshes settle; the partial-LFS follow
  250 ms after, or at once when Unity opens a scene. Each kind of work has its own lane, so a slow one
  holds up nothing else. What it finds goes out as `repo-news`, shown by `showNews` (`$lib/repo/news.ts`).
  What was already told is remembered in Rust (`fresh`, `ask`); the notification texts and the
  window-focus check stay in the UI. `e2e/background.test.ts` runs all of it against `e2e/git-server.ts`
  (git over HTTP, LFS downloads and locks, every request timed), fetching every 4 s through
  `GITGUD_FETCH_EVERY` (seconds, debug builds only; set it to 120 for the real pace).
- **Op log** (`oplog.rs`, spec §3.3): before and after each write it keeps HEAD, the branch tip and
  a file copy of `.git/index` in `.git/gitgud/oplog/` (no git process). Undo / redo refuse when
  HEAD or the staged entries changed outside gitgud (stat-only index rewrites from `git status`
  don't count). An undo / redo holds `index.lock` from its checks until the index is written and
  moves every ref in one `update-ref --stdin` transaction, so a refusal moves nothing. A write that
  fails after changing something is recorded as "<action> (failed)", so Ctrl+Z takes it back; one
  that changed nothing isn't, and leaves redo as it was. The spec says "under a private ref"; entries are
  files instead, so recording runs no git (`oplog_files.rs`: identical index copies share one
  `idx-<hash>-<len>.index.zst`, and a destructive entry's paths are in `paths-<id>-<time>.json.zst`, not
  in `log.json`; read them with `paths_of` / `entries()`). Kept: 30 days or 2,000 entries, whichever is
  more, within 500 MB (`KEEP_BYTES`), always the newest 50. `load_packed` converts a 0.9 log (raw
  `.index` copies, paths inline) on the first write; 0.9 opens the new one but can't read its copies, so
  it refuses to undo those entries before anything moves. An undo also refuses, naming the file, when
  another program holds one it would replace (`ensure_replaceable`); files that fail to come back later
  roll everything back, or the log records where it ended. Entries also keep git's
  merge files (`MERGE_HEAD`, `MERGE_MSG`, `MERGE_MODE`, `gitgud/merge.json`), so undo moves a
  merge into or out of progress exactly.
- **Merge** (`merge.rs`): `git merge --no-edit` (a clean merge commits at once, hooks run);
  prediction with `merge-tree --write-tree --name-only`; conflicts classified Unity YAML / code /
  binary (LFS, binary, or deleted on one side) and remembered in `.git/gitgud/merge.json`; text
  conflicts chunked by `git merge-file --diff3` over the index stages, with 31-character markers so
  marker-like lines in files can't confuse the parser. Resolving gives the text back the sides'
  `\r\n` line ends and, for a non-UTF-8 file (read one character per byte), its exact bytes
  (`merge::TextForm`), then writes through the to-worktree filters (autocrlf) and stages; start,
  picks and abort are destructive writes over the files the
  merge can touch. The frontend keeps per-hunk picks locally until "Save and mark resolved". Each
  resolve records how in the stop's record (`Conflict.how`, `Repo::note_resolved`: `merge.json`,
  `rebase.json` or `sequencer.json`), and `merge_state` returns the message prefilled with it.
  State reads (merge / rebase / sequencer) run no git: LFS is read from gix attributes
  (`Repo::lfs_paths`).
- **Rebase** (`rebase.rs`): prediction replays the commits `rebase` would pick (`rev-list
  --cherry-pick --right-only --no-merges`) over trees, so it names the first conflicting step without
  writing anything. `MergeChain` (`merge_chain.rs`) does it with one `merge-tree --stdin` for all steps
  (one each before git 2.49, which doesn't flush its answers) and none while a commit sits on its own parent. `git rebase` runs with
  `GIT_EDITOR=true`; the conflicts of the step it stopped on are kept in `.git/gitgud/rebase.json`.
  The op log keeps the files of `.git/rebase-merge` and the rebased branch's tip, so undo / redo
  move through a stopped rebase exactly (HEAD is detached meanwhile).
- **History edits** (`history.rs`): `history_plan(from)` lists `from^..HEAD` newest first with
  `fixup!` / `squash!` moved under their target (git's autosquash rules). Prediction replays the
  steps onto `onto` with the same `MergeChain`, keeping the conflicted tree so "Show the conflict"
  reads the file with markers; a newer `plan_preview` cancels the one under way, the prediction
  is reused while HEAD, onto and each step's (id, action) stay (a message changes no tree), and
  closing the plan drops its graph (`plan_preview_end`). A run is `git rebase -i --onto` with the todo written
  through `GIT_SEQUENCE_EDITOR` (our own `update-ref` lines with `--update-refs`); every rebase's
  `GIT_EDITOR` is a plain-`sh` script that hands git `gitgud/messages/<id>` for the step it asks
  about (a reword, or the last step of a squash chain), else keeps git's message, so commit-msg
  hooks still run. The preview is `Graph::preview`: ghost rows spliced into the topology, edge
  strokes (`Stroke::Dashed` / `Faded`) carried down the layout's lanes; `preview_rows` serves it.
  The op log records every local branch tip, so undo also moves branches `--update-refs` moved.
- **Destructive actions** (discard, pull, checkout) go through `Session::write_destructive(id, action, paths, op)`:
  `snapshot::Snapshots::take_scoped` reuses `HEAD^{tree}` directly when none of `paths` differ
  from HEAD or patches only the dirty paths via `hash-object --stdin-paths` + `gix::Repository::edit_tree`,
  falling back to `Snapshots::take` (`add -A` / `write-tree`) for unborn HEAD or large dirty sets,
  pinned in-process under `refs/gitgud/snapshots` so `git gc` keeps them. Undo restores only the action's `paths`, and
  refuses if those files changed since (checked with `hash-object` on just those paths, no new
  snapshot). Pruned entries' snapshots are unlinked by `Snapshots::sync_kept` (`OpLog::prune_now`).
- **Working copy** (`worktree.rs`): diffs per side (staged: HEAD → index; unstaged: index → work
  tree after git's to-git filters, so autocrlf files diff like `git diff`). Both hunks and individual
  clicked/Shift+clicked lines stage, unstage, and undoably discard through `git apply --cached` /
  worktree patches rebuilt from exact bytes; stale hunks are refused (`Error::Stale`). Staging 100+
  paths first writes their blobs into one pack with `git fast-import` (`prewarm.rs`: gix's to-git
  conversion, LFS files left out), then runs the usual `git add`, which finds them present: one loose
  object file per new blob costs 3+ ms on Windows (9,000 entries: 30 s → 2 s). `core.bigFileThreshold`
  bulk check-in would do the same but skips files git converts, i.e. everything under `autocrlf=true`.
  `stage_perf` (ignored) times the whole chain. `StatusList` draws 300 rows per group and more as the
  list scrolls (the selected row is always drawn); `?mock&files=9000` loads a big working copy in the
  browser mock.
- **Many changed files** (R20; `change_stats.rs`, `$lib/changes/*`, `ChangesBar.svelte`):
  the working copy shows List | Tree | Ticks (`prefs.changesView`, one global choice). Rows come from
  `paneLists` (`$lib/changes/rows.ts`), built once in `WorkingCopy` and handed to each `StatusList`: a `.meta` folds into its asset's row (and a folder's `.meta`
  into the folder), Tree compacts single-child folders and sums +/− per folder, Ticks is one tree
  where the box stages / unstages (no Staged pane). Stage / unstage stay live while a write runs (each
  click queues); `RepoActions.pending` holds where each file is going until its write lands, drawn as
  ghost ticks (a breathing box, or row in List / Tree; `docs/lab/ticks.html` A), and `landed` settles
  the mark. The filter (`$lib/changes/filter.ts`: words and
  `*` / `?` patterns over the path, `ext:` / `is:` / `dir:`, type chips) lives per repo root in
  `changesFilterFor` until cleared; header Stage / Discard act on what it shows, and Ctrl+F inside the
  working copy focuses it. `is:lfs` reads each `Entry.lfs`, set in Rust from git's own attributes (`Repo::mark_lfs`).
  `change_stats` is two `git diff --numstat` runs per side (LFS excluded; `diff.autoRefreshIndex=false`, since a
  plain `git diff` saves the index outside the write lock): `--ignore-cr-at-eol` first, then a plain one over the modified files missing from it, which marks
  them `eolOnly` (a "line endings" tag; folders of nothing else start folded); untracked text files are
  counted from disk (≤ 4 MiB). Counts are kept per file (`Repo::counted`) until its index entry, size or
  time moves, or HEAD or the attributes do; only the moved files are asked about, by path up to 100 (git
  matches each path against the whole index), else all at once. `?mock&agent` loads the lab's agent session (`$lib/dev/mockAgent.ts`;
  every mock commit then holds those files). Commit and stash details get the same bar with List | Tree
  only (the working copy's choice; Ticks draws the tree), their own filter and folds per repo kept across
  revisions (`revisionFilterFor`), rows from `revisionList` (`paneLists` over the files as one side) in
  `RevisionFiles.svelte`, and +/− from `commit_stats` / `stash_stats` (`diff-tree` numstats against the
  first parent, or `--root`; a stash's `-u` files from its third parent), loaded after the files.
- **Config & diagnostics** (`config.rs`): reads/writes `user.name` and `user.email` at global or
  repo-local scope (`Session::set_repo_identity` triggers config reload), caches `git lfs version`
  on `GitCli`, inspects/cleans bloated Bitbucket `[lfs ".../info/lfs/object/verify?upload_id=..."]`
  sections (`repo_config_health`, `clean_repo_config`, `ToolsSection.svelte`), toggles large-repo settings
  (`optimize_repo_git_config`: `feature.manyFiles` / `core.untrackedCache` / index v4 / `core.fsmonitor`),
  hashes `.git/config` without ephemeral verify entries (`config_meaningful_hash`), and reports installed git and git-lfs paths/versions.
- **Git management** (`git_tools.rs`, `GitSettings.svelte`): `inventory` probes the system and
  embedded gits side by side (version, LFS, credential helper / GCM); `Session::set_git_choice`
  validates, saves and swaps the session's `Arc<GitCli>` at once; `latest_git` lists Git for
  Windows' tags with `git ls-remote` (3 s after startup and on demand, shared through
  `$lib/gitLatest.svelte.ts`); `update_system_git` runs
  `git update-git-for-windows --yes` (exit 2 = installer started), `install_system_git` opens
  `winget install Git.Git` in its own console; `compare_config` diffs the system / global config
  both gits read; `check_remote` runs a prompt-free `ls-remote` on the open repo's remote.
- **Unity & LFS** (`unity.rs`, `unity_yaml.rs`, `lfs.rs`): detects `ProjectVersion.txt`, `Temp/UnityLockfile` (guards
  checkout/merge/rebase touching `Assets/`), Hub `UnityYAMLMerge.exe`, Smart Merge setup in local
  `.git/config` + `.git/info/attributes` (never `.gitattributes`), v1.0 per-property verification in
  `merge.json` gating `merge_commit`, `.meta` auto-pairing (`Session::{stage,unstage,discard}`) +
  non-blocking `.meta` warnings, Git LFS locks (disabled on Bitbucket Cloud per O1; yours as the
  server says with `git lfs locks --verify`, by `user.name` where it can't) + unlock-on-push
  (`push` takes the paths, `PushResult.still_locked` names the ones that failed) + inline unlock suggestion
  (`WorkingCopy.svelte`), `unity_setup_and_remerge` (Smart Merge set up and the stopped merge run again, in
  one command), quiet non-interactive `background_refresh` (`cli::GitCli::run_background`), pure-Rust multi-document Unity YAML structural diff (`UnityDiffView.svelte`)
  and GUID/`fileID` resolution (`GuidIndex`), post-merge duplicate-`fileID` / broken-reference check, and
  one-click Unity `.gitignore`/`.gitattributes` + `Force Text` check (`settings/UnitySetupSection.svelte`).
- **Merge by property** (R9, `unity_merge/`, `UnityMergeTable.svelte`, `$lib/merge/property.ts`): the
  conflicted file's three stages (LFS objects read from the local store, never fetched implicitly) are
  parsed by `tree.rs` into a tree that keeps every line, and refused unless writing it back gives the
  same bytes (the whole of mission-z-2 round-trips). `engine.rs` merges 3-way: objects by fileID,
  mapping keys recursively, `{x: , y: }` flow values per key, `m_Children` / `m_Component` and prefab
  overrides (`target` + `propertyPath`) as keyed lists (an order clash when both sides insert at the
  same place), other lists by index when no side resized them, else whole. `objects.rs` groups docs
  added or deleted on one side per GameObject / prefab instance (deleted vs edited is one clash).
  Every change is a row (clashes first; one-sided ones applied, flippable); `merge(picks)` writes from
  yours outward and runs the integrity check. Never automatic: a text Unity YAML conflict opens in the
  table, an LFS one in `SidePick` with `property_merge_offer`'s counts (or Fetch / a reason) and
  "Merge by property…" (M). An LFS result is written in work-tree form (`resolve_with_worktree`) so
  only git's clean filter runs. `corpus_round_trips` (ignored; `GITGUD_UNITY_CORPUS=<project>`)
  checks a real project. The 3D result pane ("Result in 3D", scenes and prefabs) is built on demand:
  `property_merge_draft` keeps the merged text in `Repo::drafts` (`unity_merge/draft.rs`), read as
  `Version::Draft` (`at=draft`: that file from the draft, the rest from the index), and drops the
  draft's `model_info` / inline-mesh caches on each rebuild; the resolve drops the draft. Later picks
  show "Out of date · N picks since" (`picksSince`) until Rebuild (R). `ModelViewer`'s `sources`
  (`resultSources` → `bySource`) tints the result by where each object's change came from.
- **Network** (`task.rs`, `job.rs`): long git runs parse `--progress`, map `100%, done.` counters
  to sweeping tail steps (`tail_step_after`), track `git lfs pre-push` uploads via `GIT_LFS_PROGRESS`
  (`run_push_with_progress`), guard against detached grandchildren holding pipe handles on Windows,
  disable inline `maintenance.auto` / `gc.auto` during fetch (deferred to rate-limited background
  `maybe_auto_maintain`), and cancel by killing a Windows Job Object (git starts suspended, joins
  the job, resumes), which also ends grandchildren `taskkill /T` misses. A cancelled fetch deletes
  its `tmp_pack_*` files. A pull runs `Repo::fetch_lfs_for_pull` before merging, diffing `HEAD..rev`
  in-process (`missing_lfs_between`) to skip `git-lfs` when 0 unhydrated pointers changed and skip
  `--dry-run` when no fetch include/exclude filters are set (clone still uses `fetch_lfs`).
  `GIT_LFS_FORCE_PROGRESS` puts git-lfs's fetch meter on stdout (`Meter::Stdout`); bytes come from
  `GIT_LFS_PROGRESS` lines (`task::LfsDownload`, `LfsUpload`, `Rate`). `$lib/taskProgress.ts` formats
  each phase including `"Updating view"` / `"Refreshing working copy"`. After a background fetch,
  `prefetch_upstream_lfs` runs `fetch_lfs_for_pull` in the background slot unless `prefs.lfsPrefetch`
  is off.
- **Jobs** (R19, `jobs.rs`, `commands/jobs.rs`, `$lib/jobs/*`, `components/jobs/*`): every network
  run, clone, LFS download, update, background task and write is a `Job` in `Session::jobs()` (kind,
  title, state Queued / Running / Done / Failed / Cancelled, steps, progress, waiting reason), with a
  2,000-line log and per-file rows; `cli.rs` / `task.rs` log git's commands and output into the
  thread's current job (`jobs::enter`), and the op log renames a write's job after its action.
  `Session::exclusive*` takes a title and makes a Write job unless one is current. A second network
  run on a repo queues behind the first (`Slot::Queue`, "after Pull origin/main") and is skipped when
  that one fails or is cancelled; at most `PARALLEL_NETWORK` (3) run at once across repos; background
  runs give way and are refused while anything else holds or waits. The app emits `job` on each change
  (progress throttled to 40 ms); `jobs_list` / `job_detail` / `cancel_job` / `jobs_dismiss`. The
  frontend keeps them in `jobCenter`; the strip's `JobIndicator` (S2: fixed columns, up to 3 bars, the
  shown repo's job first, failures of yours pinned) appears after 120 ms and lingers 400 ms (`Shown`),
  a small `JobsButton` taking its place while nothing runs; a bar with nothing counted yet (0 included)
  sweeps (`.job-sweep` in `app.css`, also `LoadingBar`'s) and a queued one is dotted (`.job-queued`),
  both image-only, since a scoped `.bar`'s `background` shorthand would outrank and wipe them (R21);
  `JobsDrawer` (Ctrl+J, above the strip, `prefs.panes.jobsHeight`) lists jobs with Steps / Files / Log.
  `RepoSession.network` no longer refuses a second run; the backend queues it. `?mock` fakes jobs
  (`$lib/dev/mockJobs.ts`). Ended jobs are saved to `jobs.json` beside `library.json`
  (`Jobs::keep_history`, `job_history.rs`: a writer thread, 300 ms after the last change, logs cut
  to 500 lines; repo ids dropped on load). `job_history::keep` keeps your failures until dismissed,
  then the newest 200 of your jobs and 50 background ones within 7 days; the jobs it drops go out as
  `jobs-dropped`, which `jobCenter` forgets. The taskbar button follows `Jobs::taskbar()` (your
  live transfers; writes and background jobs left out), set from the job listener in
  `commands/jobs.rs` only when it changes. A failure of yours seen live while the window isn't
  focused sends a Windows notification (`JobCenter.upsert`).
- **Graph order** (`graph::GraphOrder`, Max 2026-12-01): `Date` (`--date-order`, the default) or
  `Ancestor` (`--topo-order`). The walk keeps what it read (`History`: commits, parents, commit
  times, tips) and sorts it itself with gix's topo algorithm (a property test checks it against gix,
  same-second ties included), so `Topology::reorder` re-sorts in memory (~10 ms for 200k commits).
  It is global: `Session::graph_order`, set by `set_graph_order`, which re-sorts every open graph
  (new `graph_version`) and emits `repo-changed` for each; the tab shows "Ordering history by…" on
  the strip until the re-sorted graph is shown (`RepoSession.awaitRebuild`);
  the frontend keeps it in `prefs.graphOrder` (`GraphOrderToggle.svelte` in the History header) and
  sends a non-default choice at startup before tabs open. The CLI / MCP `log` stays in ancestor order.
- **Refresh** incrementally updates commit labels or walks only new frontier commits when reachable tips grow (`Graph::refresh`, falling back to `Topology::walk` on rewrites, unmerged deletes, or shallow repos; sharing `Layout` on label-only changes and avoiding a walk unless refs, WIP state, order, or where a shallow clone was cut changed), and bumps `graphVersion`; the frontend remounts the graph on a new version
  and keeps the open commit open (found again with `graph_find`, closed only when it is gone).
  Tabs open through `openQueue` (`$lib/repo/openQueue.ts`): the shown tab at once, hidden ones (restored
  at launch) one at a time once no shown tab is opening, a hidden tab jumping the queue when selected.
  A repo tab (`RepoView`) wires plain state classes and sub-views: `RepoExtras` / `attachRepoEffects`
  (`$lib/repo/extras.svelte.ts`), `RepoNavigation` (`navigation.svelte.ts`: what's shown, selected or
  open, dialogs included), `RepoActions` (`actions.svelte.ts`: what runs git), `RepoCommands`
  (`commands.svelte.ts`: `can`, keys, Ctrl+K) and `RepoMenus` (`menus.ts`, `rowMenus.ts`), which
  components reach through `getRepoTab()` (`$lib/repo/context.ts`; `repoTab()` for one that only lives in
  a tab, as `Sidebar` and `WorkingCopy` do, which take no action callbacks; tests give them
  `fakeRepoTab()` from `$lib/test/repoTab.ts`), `Conflicts`
  (`$lib/merge/conflicts.svelte.ts`), `HistoryEdits` (`$lib/plan/edits.svelte.ts`), `OverlapWatch`
  (`$lib/overlap/watch.svelte.ts`), `HistoryHeader`, `RepoBanners`, `RepoConflictPane`, `RepoInspector`,
  `RepoHeadsUp`, and `$lib/repo/paneSizing.ts`; the inspector shows one `Detail` (`DetailPane.svelte`);
  toolbar, keys and Ctrl+K share one `can` rule per command (the strictest; undo / redo queue while
  busy, Max 2026-11-30); `RepoSession.busy` (a write or a pull) is the one rule for what must wait, and
  `writing` leaves the pull out, since network runs queue behind it. Work that moves no file, index
  or branch (AI drafts, LFS lock / unlock, commit-graph, op-log pruning, proposal requests) runs
  through `RepoSession.call`, shown on the strip but never queued.
  After every open, write or outside change `RepoSession.present` (`$lib/repo/session.svelte.ts`,
  which also owns the write queue, `task()` and the network runs) shows the state the answer carries (`repo_state.rs`:
  status, stopped merge / rebase / cherry-pick, Undo / Redo labels; its `read` number); one older than
  the one already shown is dropped. Ref-only operations (`fetch`, `push`, `delete_remote_branch`,
  `background_refresh`, up-to-date/diverged `pull`) use `refresh_refs` and `RepoSession.presentRefs`
  so the working tree is not re-scanned. The slower reads (Unity, LFS, tags, stacks, proposals,
  worktrees, branches and stashes, which the sidebar and compare view take from `RepoExtras`) follow `extrasRevision`: the visible tab's only, 250 ms after
  status reads settle; a hidden tab catches up when shown. LFS locks (a server round-trip) are read by the
  keeper, once per repo and after lock / unlock / push / the background fetch.
- **Live refresh**: a paused watcher (`exclusive*` writes) still notes work-tree edits as dirty: the write
  patches them into the cached status with its own paths, and the pause's end reports them unless a full
  refresh began (`catch_up`). A write that fails after moving HEAD, the index or a file reports a change; one
  that moved nothing must not (a download failing offline is retried at each status read).
  `watch::RepoWatcher` (notify) watches the root, each non-ignored top-level
  folder, and `.git` HEAD / index / refs (`pause_refs` suppresses `.git` ref/config events during
  network ops while keeping worktree edits, and reports a HEAD / index / local-branch move made meanwhile
  when it ends; `pause_refs_quiet` doesn't, for the stat refresh, which compares the staged entries
  itself), debounced 100 ms (max 1 s in a storm), records bounded
  dirty paths in `WatchDirty` (`MAX_PATCH_PATHS = 64`, marking full rescan for renames, `.git` refs,
  or `.gitignore`/`.gitattributes`/`.gitmodules`) so watched `Session` status reads and scoped
  writes (`stage`/`unstage`/`discard`/line- & hunk-ops) patch cached entries via `status_of` and
  share one cached `Status` across `refresh`, `repo_state`, `unity_meta_issues`, and `overlap`
  (triggering background `git update-index -q --refresh` when `gix` reports stale stats) while unwatched
  sessions always read live from disk, and the app emits `repo-changed` with `{ id, changes }` (the
  cached status's count). `outsideChange` waits only while `busy` (a write or a pull: a fetch or push
  moves no file) and bumps `refsRevision` only when the refresh says `refsMoved` (refs or config) or
  the graph's version moved; a hidden tab only takes the count for its tab and reads once shown.
  A write that touches no file keeps the cached status unless the status key or `config` /
  `info/attributes` / `info/exclude` moved.
  Ignored folders deeper down (`Game/Library/`) are watched but not reported: `IgnoredDirs` (`ignored_dirs.rs`) asks
  git's rules once per folder, forgets them when a `.gitignore` or the index changes, and never hides a folder holding a tracked file. `scene_watch::UnityScenesWatcher` watches a Unity
  project's `Library/` (top level; one created later is watched from then on) for `LastSceneManagerSetup.txt` alone and
  wakes the keeper, which runs the partial-LFS follow check at once.
- **Images** (`image.rs`, `src-tauri/src/images.rs`): the webview loads image versions from the
  custom protocol `gitgud` (`http://gitgud.localhost/image?repo=&path=&at=` on WebView2; `at` is
  head / index / worktree / yours / theirs / commit / parent), not over IPC. LFS pointers are read
  from the LFS store (`Repo::lfs_objects`: `.git/lfs/objects`, or where `lfs.storage` points) (and `.tga` / flat `.psd` decode purely in Rust to PNG); a version that
  isn't there answers 404 with the reason as text, an LFS object not downloaded 424 (`refusal` in
  `$lib/failure.ts` reads them).
- **3D models** (`model/`, `$lib/model/*` incl. `$lib/model/events.ts`, `ModelViewer.svelte`): the protocol's `/model` serves a model
  file at a version (LFS resolved; a Unity `Mesh` `.asset` converted to GLB in `mesh_asset.rs`) and
  `/ref?path=<model>&ref=<name>` the texture or buffer it names (`Files::find_near`). Decoding,
  conversion and baking hold one of 4–8 `preview_permit`s, taken after any LFS download, never
  around it. A scene's or prefab's `model_info` starts one background `git lfs fetch` for the LFS
  objects its materials' maps and model files lack (`Session::fetch_lfs_objects`, holding their
  fetch gates, so the viewer's requests wait for it rather than run a git-lfs each). `model_info`
  returns Unity materials (`.mat` → base map / normal / colour / metallic / smoothness, custom shaders
  flagged `approximated`, their base map picked by name — colour-like first, normals / masks / noise /
  spec skipped — with `baseCandidates` for the per-shader "base map" choice in the 3D viewer's ⚠ panel,
  shared with the material viewer's), an FBX's `.meta` `externalObjects` remaps and scale, and for a prefab a
  `ModelScene` (`prefab.rs`: GameObjects, nested prefabs and variants with `m_Modifications`, stripped
  objects via Unity's `(instance ^ id) & i64::MAX` ids, built-in primitives, missing references,
  Animator clips from `anim.rs`), mirrored into three.js's right-handed space. GUIDs resolve through
  the working copy's index, falling back to the version's `.meta` files (`guids.rs`). Unity YAML is
  read per document with `yaml-rust2` (`model/yaml.rs`), not the diff parser. FBX goes through
  `$lib/model/vendor/FBXLoader.js`, three r187's loader with "gitgud:" changes (fixes for an empty
  normals layer and a geometry no model uses; a `geometryOnly` mode
  without images or textures; no `window` for camera aspect or embedded images; a `textureLoader` a worker
  sets): re-copy and re-apply them when three is
  upgraded. A standalone model file (FBX / OBJ / glTF / GLB / Unity mesh) is downloaded on the main
  thread (with progress), then parsed whole in the same worker pool (`parseScene` → `readScene.ts`:
  textures recorded, not loaded — a file name, or an embedded image's bytes — and packed by
  `packScene.ts` with the node tree, every attribute, skeletons, morphs, materials, lights and clips);
  `unpackScene` rebuilds it and loads the textures (FBX flipped, glTF not). Prefabs and scenes load
  FBX and Unity meshes `geometryOnly`: fetched and parsed on a pool
  of up to six workers (`fbxPool.ts` queues jobs in the order asked, the newest opened model's first (`preferNewest`), at most eight per worker, a dead worker's jobs failed and the worker replaced, terminated after `TERMINATE_IDLE_MS` (30 s) idle once flushed and respawned on demand;
  `fbx.worker.ts`, `readGeometry.ts`) and handed back as transferable buffers (`packFbx.ts`, which
  keeps each mesh's material names so a whole model file placed in a scene still gets its import's
  remapped materials).
  `buildPrefab` shows the hierarchy at once with a dot per mesh and `load()` streams the meshes in,
  nearest the default camera first (`view.ts`); the viewer shows a scene before its meshes and
  `stage.refresh()` compares, fits floor / light and draws unchanged static meshes instanced
  (`instancing.ts`) once both sides are in. Shadow maps redraw only when models change or move, and the stage's frame loop sleeps
  while nothing moves (canvas input, a change, playback or a camera flight wakes it). The frontend loads three.js lazily; `stage.ts` draws both versions in one WebGL context with a shared camera and clock;
  `compare.ts` matches objects by name path for the Changes tint and legend. FBX pivots are baked into
  prefab meshes as Unity's import does (`pivotOffset`).
- **Viewers** (R7; `$lib/viewers/route.ts`, `FilePreview.svelte`, `ViewSwitch.svelte` (labels 3D or
  Visual | Structure | Text), `preview.rs`):
  `viewerFor(path)` picks a file's viewer by extension; a `.meta` opens its asset's viewer with an
  "import settings changed" note; `.asset` is decided by its first object's class
  (`unity_asset_info`: 43 Mesh → 3D, 114 ScriptableObject → grid). `viewModes` / `viewModeFor` give Visual | Structure | Source,
  remembered per format in `prefs.views` (R6's prefab "Text" carries over as Structure). The
  protocol's `/file` serves any file at a version, LFS resolved (25 MiB auto-fetch), and answers a
  `Range` with 206 and at most 4 MiB, read from disk (`Session::file_range`). Binary Unity
  assets get a card (`PreviewCard.svelte`); "Open in default app" (`open_version`) writes a
  read-only copy under `%TEMP%/gitgud-open/<pid>/`, deleted on exit (stale folders after a day).
  Choices inside a viewer are remembered per format with `viewerChoice` / `prefs.viewer`.
  Shared by the viewers: `ViewerFrame.svelte` (the toolbar holding every control of the viewer, so none
  floats over the content; the fixed overlay, Close / Esc) around the image diff, font, data, PDF, audio,
  video, curve, sprite and `ModelViewer`. Where a `DiffBar` is above, its host calls `provideViewerSlot()`
  (`$lib/viewers/slot.svelte.ts`): the viewer's `facts` ("2.40 → 2.85 s · +6.1 LU") show beside the file's
  name and `DiffBar`'s one ⤢ opens the file over the lists, then fills the window; without a slot
  (conflicts, file compare, history, proposals) the viewer's own bar has both. `SwipeDivider.svelte`,
  `ViewerError.svelte`,
  `MediaClock` (`$lib/viewers/mediaClock.svelte.ts`) plays audio and video (lead player, followers
  kept within 80 ms); `SideFetches<S>` (`$lib/lfsFetch.svelte.ts`) is every per-side "Fetch LFS object"
  button's state (including `SidePick`). `versionQuery` (`$lib/images`) builds every protocol URL of a file
  version; `CompareModes.svelte` is the Side by side / Swipe / Onion pill and `swipeDrag`
  (`$lib/viewers/compare.ts`) the swipe handle's drag; `SideError.svelte` shows a version that
  can't load in its own slot ("HEAD can't load: …", with Fetch for a missing LFS object), so a
  failed older version never reads as a new file. The image diff's heatmap is read and painted
  in a worker (`$lib/viewers/heatmap.worker.ts` via `HeatmapWorker`; `paintHeatmap` is the pure
  loop), each pair read once, the result shown with a `bitmaprenderer` canvas; the worker ends
  when Diff mode does. `VersionPair` and `VersionLoad` (`$lib/viewers/sides.svelte.ts`)
  open a viewer's two versions (audio, video, PDF, font, curve, material, sprite, data): a new version or the viewer's end aborts the
  fetches under way and releases what was opened; `versionKey` names the versions for every
  viewer's load effect. A 3D load passes an `AbortSignal` into `buildPrefab`, so an abandoned scene
  asks for no more files or textures.
  Fonts (`font.rs`, `FontViewer.svelte`, `$lib/viewers/font.ts`): `font_info` reads TTF / OTF / TTC /
  WOFF / WOFF2 with `ttf-parser` (+ `woff2-patched`, WOFF1 unwrapped by hand) into names, metrics,
  axes and a hash per glyph outline; the webview draws both versions as `FontFace`s from `/file`,
  Sample / All glyphs / Metrics in the bar, added / removed / redrawn glyphs tinted.
  Materials (`MaterialViewer.svelte`, `$lib/viewers/material.ts`, `$lib/model/primitive.ts`):
  `material_view` lists every `.mat` property (Inspector labels for built-in / URP / HDRP names,
  properties a custom shader's source no longer declares marked stale), keywords and render queue;
  the 3D stage is `ModelViewer` with an `opener` building a sphere / cube / plane and a `chrome`
  snippet for the shapes in its bar; "Your mesh" opens a prefab or model from `material_users`
  (`git grep` for the material's GUID at that version, prefabs first).
  Audio (`audio.rs`, `AudioViewer.svelte`, `$lib/viewers/audio.ts`): `audio_info` decodes with
  `symphonia` (true rate, channels, length, min/max peaks per channel) and measures sample peak and
  integrated loudness with `ebur128`; the webview plays blob URLs of `/file` (AIFF through the
  protocol's `/audio`, decoded to WAV), stacked lanes on one time axis, A/B swaps the version heard
  at the same position, never autoplays, one app-wide volume (`prefs.volume`).
  Data tables (`table.rs`, `model/scriptable.rs`, `DataViewer.svelte`): `data_tables(before?, after)`
  reads CSV / TSV (`csv`, delimiter sniffed, UTF-16 / BOM tolerated), JSON (a list → one table, an
  object → a "fields" table plus one per list of records, nested fields flattened to `a.b[2].c`, key
  order kept via serde_json `preserve_order`) and ScriptableObject `.asset`s (class 114; lists of
  records → tables, references resolved to file names); rows are matched by `id` / `key` / `name` /
  first column, by position when that key repeats; cells carry `[old, new]`.
  PDF (`PdfViewer.svelte`, `$lib/viewers/pdf.ts`, `$lib/viewers/pdfdoc.ts`): pdf.js (`pdfjs-dist`,
  lazy, worker via `?url`) reads every page's text with progress; `matchPages` lines pages up by
  text (LCS, so an inserted page shifts nothing; textless scans pair by position), the rail rings
  changed / added / removed pages, text runs the other page lacks are highlighted; Side by side /
  Swipe / Onion per page.
  Video (`video.rs`, `VideoViewer.svelte`, `$lib/viewers/video.ts`): `video_info` reads MP4 / MOV
  boxes (codec, size, fps from `stts`, bitrate; WebM relies on the player); both versions stream
  from `/file` by range (`streamUrl` checks the first byte, so a refusal shows its reason) in lockstep
  (the earlier one re-synced when it drifts > 80 ms), muted at first, `,` / `.`
  step a frame, Side by side / Swipe / Onion; "Find where frames differ" samples ≤ 240 frames of
  both on hidden players and marks the scrub bar; a codec that won't play gets a card with
  "Open in default app".
  Sprite sheets (`model/sprites.rs`, `SpriteViewer.svelte`, `$lib/viewers/sprites.ts`): an image's
  `.meta` opens `sprite_sheet` — the texture's Single / Multiple slicing from `TextureImporter`,
  sprites matched by name (added / removed / moved / resized / pivot / border) — drawn over the
  texture, Slices / Pixels / Pivots in the bar, 9-slice borders on hover (always when changed).
  The PNG's own diff stays the image diff. `.spriteatlas` goes through `data_tables` as "Sprite
  Atlas": packables as a one-column table, settings as fields, packed data skipped.
  Animation curves (`model/curves.rs`, `CurveViewer.svelte`, `$lib/viewers/curves.ts`):
  `clip_curves` reads a `.anim`'s editor / float curves with slopes (infinite → step), splits
  vector curves per axis, shows quaternion rotations as unwrapped Euler keys joined by lines, and
  sprite swaps (`m_PPtrCurves`) as flipbook rows; tracks are matched by object path + property.
  The plot evaluates Unity's Hermite curves (HEAD dashed, working solid, keys as dots; changed tracks
  plotted first). "3D" plays the clip on a prefab from `clip_users` (controllers naming the clip,
  then prefabs naming those; `ModelViewer` `startClip`).
  Scenes (`.unity`): assembled by the prefab builder (`model_kind` → Prefab) and shown in
  `ModelViewer` with `merged` (the stage's "merged" mode: the working copy, plus the older version's
  changed / removed meshes as amber wire ghosts); the change list gets a filter past 8 entries and
  "Changed only" fades the unchanged clay. `unity_asset_info.objects` counts GameObjects: scenes and
  prefabs above Settings › Previews' limit (`prefs.auto3dLimit`, default 2,000) open on a card
  ("Open in 3D" / "Show Structure"). Textures in 3D come through `previewTexture()`: the protocol's
  `/image` and `/ref` take `max=<px>` and return the image shrunk (`Repo::preview_texture`, fast PNG,
  cached by a hash of the file as git stores it — content or LFS pointer; a working-copy LFS file
  unchanged since staged (git's stat check) is keyed by the index's pointer, so it shares HEAD's
  texture — so a hit decodes nothing; a miss decodes once to pixels, up to 8192², and an image that
  won't decode is an error, never served as is; a small web-format one is sized from its header)
  per Settings › Previews' "Texture size in 3D" (`prefs.textureMax`: Native /
  4096 / 2048 / 1024, default 1024); model and material cache keys include it. With `gpu=bc` (sent
  when the GPU has S3TC + sRGB, `gpuFormats.ts`) they come GPU-compressed as DDS (BC1 / BC3 with
  mips, flipped, `gpu_texture.rs` via `image_dds` encode), uploaded as is by
  `BitmapTextureLoader`; other images still decode with `createImageBitmap`. Only LOD0 of a LOD
  Group is drawn. Meshes stored inside a scene or prefab, or in another YAML file (a Mesh
  `.asset`, another prefab) (`MeshRef::Inline`, with a content `key`
  so both sides and reopenings share them) are served as GLB by `fileID` through the protocol's
  `/model?…&mesh=`, or several per answer with `&meshes=a,b` (`Repo::inline_meshes`,
  `meshBundle.ts`; `inlineBatch.ts` asks 32 at a time). A scene's or prefab's `model_info`
  carries its model files' infos (`models`), so the viewer doesn't ask for each. While a big
  scene's "Open in 3D" card shows, `warm.ts` starts both sides' `model_info` (`sceneInfo.ts`,
  taken once by the opening) and then one `warm_textures` with every side's maps (a newer one
  stops the one under way); a texture being
  prepared sits in the cache as an in-flight entry, so concurrent requests share one result.
  Unity Terrain (`model/terrain.rs`, `terrain_glb.rs`): a Terrain component (class 218) becomes
  `MeshRef::Terrain` naming its TerrainData asset, which Unity always writes as binary (usually LFS).
  `model/serialized.rs` reads Unity binary serialized files, formats 17–22 (header, type trees with
  the common-strings table, objects, externals with Unity's nibble-swapped GUIDs), and decodes any
  object through its type tree (primitive vectors kept flat). The heightmap (`m_Resolution`, or
  `m_Width` / `m_Height` before 2019.3; x fastest, rows along z; heights / 32766) becomes a grid mesh
  (at most 513 × 513 samples, x mirrored); the painted layers (TerrainLayer assets, or the older
  `m_Splats`) are blended by their alpha maps (Texture2D RGBA32 / ARGB32 inside the asset, bottom row
  first) into one texture of Settings › Previews' size (Native: 2048) and embedded in the GLB that
  `/model?…&terrain=1&max=` serves (`Repo::terrain_glb`, kept in the disk cache by the terrain's and
  layer textures' content). The viewer loads it with its material, once per content key. Trees,
  detail meshes and holes aren't drawn (no VEX terrain has trees, 2026-11-26).
  Gitignored assets (asset packs kept out of git): `Repo::file_at` reads them from disk in every
  version when a version lacks them (`Repo::ignored_on_disk`, cached per path and per ignored folder,
  cleared on refresh); `Files::has` lets GUIDs resolve to them, `Files::key` gives them the same disk
  key in every version (so both sides share one load), and `ModelInfo.from_disk` counts them for the
  viewer's note. `Files::new` takes its listing from `Repo::listings` (per commit tree; the index's
  until refresh), since a scene builds one per model.
- **Updates and channels** (R22, plan `docs/channels.md`; `src-tauri/src/updater.rs`,
  `$lib/updates.svelte.ts`, `UpdateDialog.svelte`, `settings/UpdatesSection.svelte`, `$lib/version.ts`,
  `$lib/whatsNew.svelte.ts`, `WhatsNewView.svelte`, `scripts/release/*`):
  two channels, Release and Dev (`prefs.updateChannel`, the build's own channel until picked). Release
  reads `releases/latest/download/latest.json` (every install since 0.1 asks it, so `latest` must stay
  a release); Dev reads the `channel-dev` prerelease's `latest.json`, always the newest of dev and
  release. A dev build is `X.Y.Z-dev.N` (N = the commit count; above the newest release, below the
  next), set at build time through `GITGUD_VERSION` (Vite's `__APP_VERSION__`, core's `APP_VERSION`,
  which also keys the disk caches) and a Tauri `--config`, never written to the version files.
  `update_check(manual, channel, older)` passes a `version_comparator` (`older`: the release to go
  back to); `update_channels` reads both heads for Settings › Updates' cards (C1). Choosing Release on
  a newer dev build keeps it ("You're ahead of Release", S3) with "Go back to X now…" as its own,
  confirmed step (the dialog lists the dev notes it takes away). `GITGUD_UPDATE_ENDPOINT` (debug only,
  `{channel}` in it) points the checks at a local server. Checks run at startup, then every
  `prefs.updateEvery` (default 6 h), never by themselves in debug builds; the popup offers Skip this
  version / Later / Install and restart (passive NSIS); a portable copy gets the release page. A dev
  build shows an amber `dev` chip in the title bar (M1), dotted until its notes are opened
  (`prefs.notesSeen`); What's new is a tab after Library (W1, Ctrl+W closes it) that opens by itself on
  the first run of a newer release (`onLaunch`, `prefs.lastRun`). Notes come from `docs/changelog/`
  (`README.md` there): `next.md` and `<version>.md` for releases, `dev/next.md` and `dev/<version>.md`
  for dev builds, read at build time by the `virtual:changelog` Vite plugin (`src/build/changelog.ts`,
  marked) and by the site. Branches: `dev` takes direct pushes, `main` only PRs (rulesets from
  `pnpm github:setup`). `pnpm dev-build --local|--remote [--e2e] [--dry-run]`
  (`scripts/release/devBuild.ts`, from `dev` only) drafts `dev/next.md` from the commits when it's
  missing and stops; else commits it as `dev/<version>.md` (`Dev build <version>`), pushes, then either
  runs the checks, builds (`build.ts`: `prepare-bundle.ps1`, `tauri build`, `package-portable.ps1
  -Version`) and publishes here (`publish.ts`: a prerelease never marked Latest, the `channel-dev`
  manifest moved forward, the release endpoint checked to still serve a release, dev releases pruned
  to 20), or starts `.github/workflows/dev.yml` on GitHub. `pnpm release <x.y.z> [--hotfix]
  [--skip-checks] [--dry-run]` (`release.ts`, on `dev`, or a `hotfix/*` branch off `main`) dates
  `next.md` as `<version>.md`, bumps the five version files + `Cargo.lock`, commits `Release vX`,
  pushes and opens the PR into `main`; merging it runs `release.yml` (`ci.ts release`: an untagged
  version in the files is a release), which builds and publishes as Latest and tags the merge commit.
  The signing key is `%USERPROFILE%\.tauri\gitgud.key` locally (`pnpm package` builds the file
  version) and the repo secret `TAURI_SIGNING_PRIVATE_KEY` in Actions. `ci.yml` runs on pushes to
  `main` / `dev` and on PRs into `main` (its `checks` job is the required status; a PR also uploads
  an installer); Rust caches are saved from `main` and `dev` only. Building locally must run outside
  the Claude app: its MSIX-virtualized `%LOCALAPPDATA%` can hold a stale NSIS cache that breaks
  bundling. Saved files must stay readable by older builds (going back to Release): only add optional
  fields; a breaking change bumps the file's own `version`, which an older build refuses without
  writing (`library.json` does).
- **UI review 2** (2026-12-15, `docs/lab/ui-review-2.html`): every row answers a right-click; a menu
  names its thing once as a heading, drops entries that never apply, and greys the ones that can't run
  now with the reason. The toolbar's branch pill (Ctrl+Shift+K) opens a searchable branch picker, a
  commit's "+N" the list of its refs, a file's history the picked version's diff under the list.
  `PaneGuard.svelte` is the error boundary around each pane, tab and dialog (`CrashCard` in its place;
  `CrashPage` from `+layout.svelte` when the whole page breaks; `hooks.client.ts` keeps the real
  error). A switch git refuses because of edits offers "Stash and switch" (`stash_and_checkout`, one
  undo step; the edits come back if the switch fails), and `leftStash` (`$lib/refs/leftStash.ts`)
  shows that stash on return to its branch, never applying it (Rust marks it: `StashEntry.leftFor`, from
  `.git/gitgud/left-stashes.json`). **Text size** (`$lib/textSize.ts`,
  `prefs.textSize`, 90–150 %, Ctrl + / − / 0): `set_text_size` sets WebView2's zoom, so
  `devicePixelRatio` changes and every fit follows through `screenScale`, and scales the window's
  minimum size; `+layout.ts` applies it before the first paint.
- **App stats** (`app_stats.rs`, `AppStatsBar.svelte`, `$lib/appStats.svelte.ts`, R8): `app_stats`
  samples gitgud's process tree with `sysinfo` (CPU as a share of the whole machine; RAM split app /
  WebView2 / git and helpers, using `PROCESS_MEMORY_COUNTERS_EX2` private working set on Windows so
  shared Chromium/OS pages aren't counted per WebView2 process, falling back to `sysinfo` working set);
  the frontend polls it every 2 s while the window is visible and keeps
  40 s of CPU for the trace. The cache stat is `repo_caches(roots)` (3D previews + GUID index per
  repo, an open repo's shared `Repo` reused, missing folders left out) plus the viewers' in-memory
  model cache; its popover's Clear is `clear_repo_caches(root)` (`Repo::clear_caches`) and
  `modelCache.clear()`, never LFS objects or the commit-graph. A repo tab reads it every 10 s; the
  Library tab totals every repo when shown and when the popover opens, never on a timer.
- **Partial LFS** (R10-B; `partial_lfs.rs`, `LfsDownloadsDialog.svelte`, `$lib/lfs/partial.ts`): a
  repo downloads only the LFS files its chosen scenes use. `PartialState` (Build Settings' scenes on /
  off, more scenes, "kept by you" paths) lives in `.git/gitgud/lfs-partial.json`; `plan` lists HEAD's
  LFS files (`git lfs ls-files --json`, 2.6 s of a 2.8 s mission-z-2 plan, so its list is kept in
  `Repo::lfs_listing` per HEAD + staged blobs, and what's downloaded is read from the work tree each
  time: a replan after an edit takes ~0.4 s) and follows GUIDs (`guid` / `m_GUID`, YAML and JSON, `memchr`)
  from the scenes through referencing assets and every reached file's `.meta`, fetching LFS-stored
  scenes / prefabs into `.git/lfs` (`git lfs fetch --include`) to read them (a newer plan for the repo
  cancels the one under way, killing its fetch: `Session::lfs_plans`); Unity's always-loaded
  files (outside `Assets/`, code / DLLs, `Resources`, `Editor`, `StreamingAssets`, `Gizmos`,
  `AddressableAssetsData`) and kept paths are walked too. `apply` writes the wanted files to
  `lfs.fetchinclude` (whole folders collapsed below the top level; wildcard-like characters become `?`)
  in `.git/gitgud/lfs-include.config`, which `.git/config` includes (`include.path`), since the list can
  pass Windows' command-line limit;
  runs `git lfs pull`, and turns unneeded files back into pointers (unmodified, object in the store;
  refused while Unity is open), so Sourcetree and the terminal follow the same choice. Downloads are
  added to `kept`, since git-lfs would turn a downloaded file outside the include list back into a
  pointer when it next changes. Not in the op log: every file it touches can be downloaded again.
  Objects are fetched without the write lock (`partial_lfs::download`); only the step that writes them into the
  work tree takes it, through the `Alone` callback its callers pass, so staging and commits go on meanwhile.
  R17 / R18: every file of the plan (`PlanFile`) has a `Part`, first that applies: Scenes (what
  the followed scenes reach), Always, Kept, Shapes (every model file — fbx / obj / blend / dae / …
  — outside a Lean pack, so props keep their shape in Unity), Cloud. Packs are the first folder under
  `EXTERNAL_PACKS` / `Plugins` / `DEBUG` (a sandbox under `DEBUG`), else `Assets/X/Y`; a pack's level
  is All (its path in `kept`), Lean (in `lean`: its meshes stay in the cloud) or Auto. `PartialState`
  also keeps `off` (switched-off scenes) and `seen` (packs not new any more). Scenes carry what they
  alone need (`SceneShare.alone`); edited or unpushed scenes / prefabs become roots and edited LFS
  files Kept, both `adopt`ed into the state. `update(state?, limit)` only adds: saves the state,
  sets the include list, runs `git lfs pull`, and above `limit` waits (`Followed.waiting`); only
  `apply` (Free) makes pointers. A pull follows with `ask_above()` (`ASK_ABOVE`, 500 MiB; debug builds
  take `GITGUD_LFS_ASK_ABOVE` bytes for e2e) and returns
  `PullResult.lfs`; any other HEAD move, an edit, or a scene Unity opened (`Library/LastSceneManagerSetup.txt`,
  unfollowed ones become `offers`) is caught by `Session::lfs_follow_check`, cached by `follow_key`
  (HEAD, the state file's and Unity's mtimes, edited paths), which the keeper calls: under the limit it
  downloads at once on the strip, above it or for an offer the tab (`$lib/lfs/follow.svelte.ts`) shows
  `LfsHeadsUp` (and a notification when the window isn't focused), each amount / scene once. Following an
  offered scene is one command, `lfs_follow_scene`. The dialog (`LfsDownloadsDialog.svelte` +
  `src/lib/components/lfs/*`) is R18's D2 pack shelf: donut and legend, scene chips with switches and Unity's offers, filter pills and search (a pack, prop or
  file), a card per pack (three clay pictures, gauge in the five colours, why line, Lean / Auto / All;
  raising downloads at once through `update`), an opened card's tree, and the gathered "Free…" footer.
  Clay pictures (`$lib/lfs/clay.ts`, `ClayPicture.svelte`) assemble a prefab without textures on one
  shared renderer, one at a time once the card is in view, kept for the session and, when no mesh was
  missing, in the disk cache (`$lib/lfs/clayCache.ts`: `/geometry` under `clay|<sha256 of the scene and
  its model files' keys>|CLAY_VERSION`). They download nothing: `model_info`'s `fetch: false`
  (`Repo::model_info_unfetched`, never kept) and `/model`'s `fetch=0`; meshes not here are left out
  of the picture. `?mock` has a file-level
  mission-z-2 (`mockLfsPlan`; no 3D, so the pictures stay placeholders there).
  `clone_repo(.., skip_lfs)` clones pointers first (`GIT_LFS_SKIP_SMUDGE`), then applies the build's
  scenes. Real projects: `GITGUD_LFS_CORPUS=<repo>` runs the ignored `plans_a_real_project`.
- **Overlap radar** (R11-B; `overlap.rs`, `$lib/overlap/radar.ts`, `OverlapMark` / `OverlapHeadsUp`):
  `overlap` intersects your work (working copy + `diff <merge-base> HEAD`) with `log <merge-base>..<target>`
  for the upstream, then the main branch (`origin/HEAD`, else main / master) when it differs, limited to
  its last 7 days, unless the repo's local `gitgud.overlapMain=false` (Settings › Overlap radar, per
  repo); `.meta` folds into its asset. Main-branch files carry `trunk`: the banner, strip and heads-up
  name them by their own branch and offer "Merge origin/main…" (the merge dialog), never a pull. Risk: won't merge (`check-attr` filter=lfs or merge
  unset / binary, binary bytes, deleted on one side), else `git merge-file` over base / theirs / the work
  tree's file in git form, written to `.git/gitgud/overlap/`. Refs, the setting and the merge base are read
  with gix, and git runs only when there is something to compare; the answer is kept (`Repo::overlap`) until
  HEAD, a target's tip, your changed paths, an overlapping file, the attributes or the day change; each
  text file's risk is kept by (base, tip, path) and its stamp on disk, so a save re-merges only that file. It looks at the
  remote-tracking refs, so it is only as fresh as the last fetch; the keeper runs both. Each won't-merge `path@newest commit` gets one heads-up (a
  toast over the history; `notify` → `tauri-plugin-notification` when the window isn't focused, off with
  `prefs.overlapNotify`). A dirty file offers "Commit, then pull" (git won't pull over it, and the conflict
  view needs a merge, not a stash pop): the next commit runs the pull. The toast is the one that asks;
  above the commit box a quiet `StatusLane` notice (`laneLine`) counts the files and its Show selects
  them, and both stay away during a plan, merge or rebase. `GITGUD_OVERLAP_CORPUS=<repo>` runs
  the ignored `runs_on_a_real_repo`.
- **Compare** (R12-B; `compare.rs`, `CompareView.svelte`, `RefPicker.svelte`, `$lib/compare/points.ts`): a
  `Point` is a rev (`rev-parse --verify <rev>^{commit}`, refused otherwise) or the working copy.
  `Brings` diffs B against `merge-base A B`; it falls back to `Snapshot` (A against B) when there's no
  base or A is the working copy, and says so in `Comparison.mode`. Tree diffs are gix, no renames
  (hyperdash Prod → PartyGame: 80,199 entries in ~0.5 s debug); the working copy side is `git diff
  --name-status <commit>` plus the untracked files of the cached status. Commit lists are `--no-merges`, counted in full, the
  newest 500 listed. File views go through the usual viewers with `from` / `to` as protocol versions
  (`commit` or `worktree`); `compare_file_diff` / `compare_unity_diff` read the two blobs (the work tree
  in git form). `take_version` is a destructive write (`checkout <rev> -- path`, or `rm` when B lacks
  the file), so Ctrl+Z restores it. The view takes over graph and inspector like the conflict view
  (`comparing` in `RepoView`); "merging would conflict" reuses `predict_merge` when A is the current
  branch. The file list is the commits' (`RevisionFiles`, with its filter and List | Tree),
  folders folded above 300 files; `compare_stats` counts its +/− up to 5,000 files.
  `GITGUD_COMPARE_CORPUS=<repo>
  GITGUD_COMPARE_A=<rev> GITGUD_COMPARE_B=<rev>` runs the ignored `compares_a_real_repo`.
- **Explorer, terminal, editor** (`launch.rs`, `$lib/launch.ts`): each action is planned as a `Launch`
  (program, args, folder) by pure functions over a `Finder` (what's installed: `wt.exe` on PATH, Git
  Bash beside git, VS Code's `Code.exe` (never `code.cmd` through `cmd /C`: it mangles quoted paths),
  Rider under JetBrains / Toolbox, Visual Studio via `vswhere`), then `spawn`ed. Paths come from the
  webview as root + repo-relative path and are refused if they climb out (`paths::inside`); a deleted
  file reveals or opens a terminal in its nearest existing folder. Windows Terminal falls back to
  PowerShell when `wt` is missing; the choices are `prefs.terminal` / `prefs.editor` /
  `prefs.editorProgram`. `launchItems(root, path, onerror)` builds the menu entries every surface
  uses. `detects_tools_here` (ignored) prints what this machine has.
- **Remotes & SSH** (`remotes.rs`, `ssh.rs`, `remote_url.rs`, `settings/RemotesSection.svelte`,
  `settings/SshSection.svelte`, `$lib/ssh.ts`): remotes are read with one `config --get-regexp` and
  written with `git remote …` (not in the op log); `swap_protocol` maps HTTPS ⇄ SSH (Azure's `v3/`
  form, `ssh.bitbucket.org` / `ssh.github.com` back to the web host); moving a remote HTTPS → SSH keeps
  the old URL in `remote.<name>.gitgudHttpsUrl`, offered back while it maps to the SSH URL (so a
  `user@` in it survives the round trip). `Ssh::for_git` runs the
  OpenSSH beside git (`usr/bin` of Git for Windows / MinGit, which is what git's
  `GIT_SSH_COMMAND="ssh -o BatchMode=yes"` from `cli::non_interactive` resolves to), `.ssh` under
  `HOME` else the profile. Hosts are the open repo's SSH remotes plus `~/.ssh/config`'s plain `Host`
  names; the keys each is offered come from `ssh -G`. A test login is `ssh -T` in BatchMode (ok
  unless ssh's own exit 255); "Use for <host>" rewrites that host's `Host` block (identity lines
  replaced, `IdentitiesOnly yes`) or inserts one before the first `Host` / `Match`, written in place
  so the file's ACL stays. Trusting a host appends the `ssh-keyscan` lines the user saw, checked to
  name that host. Key names are plain file names inside `.ssh`. `overview_here` (ignored) prints
  this machine's setup. The text Copy menu is `blockBrowserMenu`'s return in `+page.svelte`: it
  shows only when no component menu took the right-click.
- **Your repos on GitHub / Bitbucket** (`hosting.rs`, `RemoteRepoList.svelte`, `$lib/remoteRepos.ts`):
  `list_repos(host, login)` takes the login git's credential helper (GCM) keeps for the host
  (`git credential fill`; `saved` never prompts, `ask` may open GCM's sign-in, `replace` rejects a
  refused one first) and calls the API with `ureq`: GitHub `/user/repos` (Link pages), Bitbucket
  `/user/workspaces` then `/repositories/<slug>?role=member` per workspace (the cross-workspace
  `?role=member` listing is gone), Bearer then Basic. A login that worked is `approve`d, as git
  does. Picks fill the HTTPS URL. `lists_my_repos_here` (ignored) lists this machine's.
- **Caches** (`caches.rs`, Settings › Caches): the GUID index is updated from changed `.meta` files
  (size + mtime), saved to `.git/gitgud/guid-index`, built in the background when a Unity repo opens,
  and marked stale (not dropped) on refresh; `.meta` GUIDs are kept per blob and per commit tree;
  `model_info` results per (path, commit tree), the index's / work tree's until the next refresh
  (`model/cache.rs`, 2,048 entries); a prefab build assembles each nested prefab once and parses
  only the YAML classes it reads (`yaml::docs_reading`, in parallel past 1 MB); each level's nested
  prefabs are read and parsed together ahead of the walk, model `.meta`s once per build, and `.mat`
  files after the walk, read together (`Files::prefetch`, rayon). On disk (`disk_cache.rs`,
  `.git/gitgud/cache/`, keys include the app version, LRU-pruned to 1 GB in the background on
  open): scene / prefab `model_info` at commit trees, shrunk textures by content
  (`Repo::shrink_texture`), and model files' meshes as the viewer's workers parsed them
  (`geometryCache.ts` / `packedBytes.ts`, protocol `/geometry?key=<kind>|<content key>|<PARSER_VERSION>`:
  a GET hit skips the fetch and the parse; fresh parses are POSTed back only once the worker pool
  has been idle 1 s, since the protocol answers at most one request per core at once, and a panic
  in a reader answers 500); Settings › Caches › 3D
  previews shows and clears it. Reopening a repo
  that is already open (a reloaded window) shares its `Repo` and caches (`Session::reuse_or_open`)
  unless its config changed. `Repo::inline_mesh` indexes each scene version's Mesh documents
  once (`InlineSource`) and keeps both sides of a compare. Every `model_info` carries a
  content `key` (blob id, or a work-tree file's size + time), and `$lib/model/cache.ts` / `shared.ts`
  share loaded model files and Unity materials by it across viewers (both compare sides, reopenings),
  marked `userData.shared` so `ModelStage.release` leaves them; 256 MB budget, LRU, trimmed 250 ms
  after additions settle (`TRIM_DELAY`), not once per mesh, and cleared after `IDLE_CLEAR_DELAY` (60 s)
  when no `ModelViewer` is visible or immediately on document hide when unretained. A growing scene is compared once
  complete (`setModels(.., growing)`), geometry keys cached per geometry. `cache_stats` /
  `clear_unity_caches` feed the Caches section with the commit graph and LFS objects. Dev builds
  optimize dependencies (`[profile.dev.package."*"]`).
- **Diffs** (`diff.rs`, `$lib/diff/*`) are gix histogram + slider heuristics, 3 lines of context, against
  the first parent, no renames, with optional whitespace normalization (`ignoreWhitespace`) keeping
  original line text. The frontend adds syntax tokenizing (`highlight.ts`), word/token intra-line spans
  (`intraline.ts`), responsive auto-split at ≥ 1400 px, line selection, `ModalShell.svelte` (focus trap & restore + Escape) sharing overlay chrome across `CommandPalette.svelte`, `?` shortcut sheet (`keymap.ts`, `ShortcutSheet.svelte`), `QuickSwitch.svelte`, and `Ctrl+,` settings (`SettingsModal.svelte`: the rail and one `components/settings/*Section.svelte` per section, their buttons' busy / error handling through `settings/action.svelte.ts`; its search hides the sections that don't mention the words and marks them, `$lib/markWords.ts`), `ConfirmDialog.svelte` (what asks before it acts, its note saying whether it can be undone), `anyModalOpen()` (`$lib/modal.svelte.ts`, for global keys), `ArmedConfirm` (`$lib/armedConfirm.svelte.ts`), `toggleSet` (`$lib/sets.ts`), and
  plain-English git error explanations (`errors.ts`, `ErrorBanner.svelte`: one line, with Retry from
  `session.retry` for a failed network run and Show log opening its job, else Details). Every file diff shows
  through `FileDiffPane.svelte` (working copy, commit, stash, compare, proposal): one keyed load
  with a stale guard, structural Unity diff first, the visual viewers, image diffs, LFS fetch and
  the auto split; a working-copy file's viewer or image reloads only when its `file_stamp` changes. Its bar is
  `DiffBar.svelte` (name, History, Split, the rest in ⋯), on the `.fbar` class the conflict views'
  bars use too, names through `FileName.svelte` (the folder is cut first). `CommitDetail` / `StashDetail`
  are a card each over `RevisionDetail.svelte`. Right-click menus are grouped (`ContextMenu`'s `grouped`),
  with "Stash only this file…" (`stash_files`) and "Ignore…" (`ignore.rs`, `IgnoreDialog`) on changed files.
  `DiffView` draws rows (`$lib/diff/rows.ts`) in blocks of 200, highlighted only once drawn: the
  first two at once, the others as they near the view (`DrawnBlocks`, `$lib/drawnBlocks.svelte.ts`,
  also the compare tree's rows).
- **Stacks, LFS Cache, AI Drafting & Agent Setup** (`stacks.rs`, `lfs.rs`, `ai.rs`, `remote_url.rs`):
  detects stacked branch chains rooted on trunk (`depth >= 2`), builds per-level GitHub/Bitbucket
  compare PR URLs, and restacks chains undoably via `git rebase --update-refs`;
  inspects the LFS store's size and runs `git lfs prune`; detects installed coding CLIs
  (`claude`, `codex`, `gemini`) to draft commit messages from `--cached` diffs without reading API
  key values; writes agent setup instructions (`SKILL.md` / `gitgud.mdc` / `GITGUD_AGENT.md`) from
  both CLI and Settings; refreshes index stats (`update-index --refresh`), highlights commits
  still on origin (`stale_origin_commits`) as faded graph rows after rewrites, prompts to build
  `commit-graph` on repos >= 500 rows, records capped local latency samples (`recent_timings`), and
  imports dirty linked worktrees (`worktrees_list`, read with gix, / `propose_from_worktree`) into proposals.
- **Tags, File History & Blame, Reflog & Commit-Graph** (`tags.rs`, `blame.rs`, `oplog.rs`,
  `ops.rs`): lightweight/annotated tags with create/delete/push (`TagDialog.svelte`, `Sidebar.svelte`),
  `--follow` file commit history and porcelain blame annotations (`FileHistoryBlame.svelte`), op log
  storage stats & 30d/2000-entry pruning plus `git reflog` recovery (`OpLogPanel.svelte`), and
  optional `git commit-graph write --reachable --changed-paths` optimization.
- **Agent Proposals & CLI/MCP** (`proposals.rs`, `crates/gitgud-cli`, `ProposalView.svelte`): agents
  inspect `status` (incl. untracked files without `git add -N` and stable hunk IDs), `diff`, `log`,
  `show`, `locks`, and submit isolated proposals built via temporary `GIT_INDEX_FILE` under
  `refs/gitgud/proposals/<id>` + `.git/gitgud/proposals/<id>.json` without touching the user's index
  or branches. Never exposes commit/checkout/merge/rebase/push over CLI/MCP. Non-blocking Unity risk
  flags (`.meta` pairs, unlocked LFS files, deleted files), sidebar Inbox (`Sidebar.svelte`: Ctrl /
  Shift-click selects several; "Reject N", "Clear" and Del ask for a second click within 3 s, since
  rejecting isn't in the op log; `proposal_reject` takes a list), dashed
  ghost rows (`Graph.svelte` / `topology.rs`), 3-way replay onto moved `HEAD`, and `approve` (undoable;
  refused while other changes are staged) / `request_changes` / `reject` in `ProposalView.svelte`.
  Only pending proposals can be withdrawn or rejected; ids are checked before they become file names.
  `proposals_list` returns an `Inbox`: the proposals, and the ones that don't read (damaged, or from a newer gitgud)
  with their reason, which the sidebar lists with Remove (`proposal_remove`: file and ref, not undoable).
  The MCP server opens the repo once and runs each tool call on its own thread, so a long
  `proposal_wait` doesn't hold up `ping` or other calls.

## Website

`site/` is the public website (decided in `docs/lab/decisions.md` W1–W3), a standalone SvelteKit
static package (Svelte 5, its own `pnpm-lock.yaml`, not part of the app's build). It looks like
gitgud: a title bar, a History pane whose rows are the page's sections (`$lib/content.ts`
`HOME_ROWS`, graph from `$lib/rail.ts`, HEAD follows the scroll), and commit-detail sections. The
hero's graph grows into that pane as you scroll (W3 T1): `--p` on `:root` runs 0 → 1 over the top
75vh, and `Hero.svelte` lerps the dots to the rows and the headline onto the first section's title
(`$lib/motion.ts`). On phones the pane is a top bar with the current row and a dropdown. Release
data is read from the GitHub API at build time (`$lib/release.ts`; `GITHUB_TOKEN` if set): the
download links, and the Changelog page (notes without their title, Downloads and Verification
sections). Pages serves it under `/gitgud` (`SITE_BASE` overrides; dev runs at the root).
`.github/workflows/pages.yml` builds and deploys on pushes to `site/` and after each Release run.
Screenshots in `site/static/shots/<name>-<dark|light>.png` come from `e2e/site-shots.ts`: the debug
build on the repos `e2e/demo.ts` makes (`skyhop`, its prefab clash, a 50k-commit `starport`), each
shot in both themes; the sync shot fetches through a throttled `ext::` transport to catch the meter.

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
pnpm vitest run
pnpm vitest run <file> -t "<name>"  # single frontend test
pnpm e2e                            # debug build, then e2e/*.test.ts against the real window
pnpm dev-build --local | --remote           # a Dev build from dev: notes from docs/changelog/dev/next.md (--dry-run: preflight only)
pnpm release 0.10.0                         # on dev: notes, bump, commit, PR into main; merging it releases (--dry-run: preflight only)
pnpm dev                            # then /?mock or /?mock=merge: the UI on a fake backend, in a browser
                                    # (/?mock: Shift+E on a commit opens a history plan)
cd site; pnpm install --ignore-workspace; pnpm dev   # the website on :5180 (pnpm test / check / build there)
node e2e/site-shots.ts [name...]    # the website's screenshots, from the debug build on demo repos
```

The first `pnpm dev` takes about a minute to pre-bundle dependencies before it listens.

Every feature is tested at each layer it touches:

- **Core** (`crates/gitgud-core`): unit tests next to the code, integration tests in `tests/`. They
  use the real `git` in temp dirs, never a mocked git. `testing::TestRepo` (feature `test-util`)
  builds throwaway repos through the git CLI, with a fake clock so commit dates (and so orders) are
  deterministic. Gix-based reads are checked against the CLI as an oracle: `cli_status()` parses
  `git status --porcelain=v2`, `cli_topo()` parses `git log --topo-order`, diffs are compared with
  `git diff`. Writes run with real hooks (`.git/hooks` scripts) in tests. Pure algorithms get
  `proptest` property tests (graph layout invariants; diffs that must rebuild both sides); keep
  `proptest-regressions/` and `tests/*.proptest-regressions` committed. Watcher tests are
  timing-based: wait generously for an event, use a quiet window to show none came. Remotes in
  tests are bare clones in temp dirs; a hanging remote is an `ext::sh <script>` transport
  (`protocol.ext.allow=always`) whose script records its processes' `/proc/$$/winpid`, so cancel
  tests can check with `tasklist` that nothing survived.
- **Commands** (`src-tauri`): tests go through Tauri's real IPC path (`tauri::test`, the `Ipc`
  helper in `lib.rs`) with JSON args as the webview sends them, on `TestRepo`s. Commands are `async`
  so they stay off the main thread; network and other long work (fetch / pull / push, clone, LFS,
  compare, overlap, AI drafts, blame...) runs through `blocking`, on tauri's blocking pool, so it
  never holds an async worker other commands wait on. `build.rs` hands the Windows manifest to the linker for every
  target; without it, test binaries die with `STATUS_ENTRYPOINT_NOT_FOUND`.
- **Frontend** (vitest + jsdom + Testing Library): `$lib/test/ipc.ts`'s `mockCommands` answers
  commands from typed handlers. An unmocked command fails the test. Add every new command to
  `Commands` in `$lib/api/client.ts` (re-exported from `api.ts`), plugin commands (`plugin:dialog|open`) included. Logic sits in plain TS
  modules with their own tests (`$lib/graph/*`, `$lib/merge/*`, `keys.ts`, `working.ts`);
  components stay thin. Global keys are tested by firing on `window`. jsdom has no canvas or
  layout: the setup installs a recording 2D context (`$lib/test/canvas.ts`), and tests stub
  `clientHeight`. `mockCommands` mocks events too: `emit("repo-changed", { id, changes })` reaches the
  page. testing-library's `rerender` re-fires every prop; to show what one prop change reruns, mount
  with `mountLive` (`$lib/test/liveProps.svelte.ts`) and set that prop.
- **Real app** (`e2e/`): `launchApp(env)` starts `target/debug/gitgud.exe` with a throwaway WebView2
  profile, and Playwright drives it. `e2e/repo.ts` mirrors `TestRepo`; `generate(n)` makes large
  histories with `git fast-import`. Pass `GITGUD_OPEN` to open a repo, since native dialogs can't
  be driven. `e2e/updater-build.ts` (run first by `pnpm e2e`) makes the dev build `updater.test.ts`
  runs, in `target/e2e-updater/`: its own version and signing key, and a stand-in installer that only
  records its arguments, so nothing installed is touched. Performance targets from spec §6 are
  asserted here (10k commits: open + first rows ≤ 300 ms; an outside edit visible ≤ 300 ms). Files
  run one at a time (one CDP port).
  Screenshots go to `e2e/out/` (ignored). Windows only.
