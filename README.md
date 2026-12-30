<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="96" alt="gitgud icon">
</p>

<h1 align="center">gitgud</h1>

<p align="center">
  A fast desktop Git client for Windows, built for Unity projects, big LFS repos and coding agents.<br>
  Every local action undoable. Real git underneath.<br>
  <a href="https://happyrave.github.io/gitgud/">happyrave.github.io/gitgud</a>
</p>

<p align="center">
  <a href="https://github.com/HappyRave/gitgud/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/HappyRave/gitgud"></a>
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows-0078D6">
  <img alt="Built with" src="https://img.shields.io/badge/Tauri%202-Rust%20%2B%20Svelte%205-24C8DB">
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/working-copy-dark.png">
  <img src="docs/screenshots/working-copy.png" alt="gitgud: commit graph, branches and the working copy with a line-level diff">
</picture>

---

## Why gitgud

- **The Git client for Unity.** LFS done properly (status without smudging, partial downloads, locks),
  Unity Smart Merge set up for you, a `.meta` guard that treats an asset and its meta as one unit,
  structural prefab and scene diffs, merge by property, and 3D previews of models, prefabs and scenes.
- **Ctrl+Z for git.** An op log records HEAD, branch tips and the index before and after every local
  write. Discards snapshot your files first, so even those come back.
- **Agents propose, you approve.** A CLI and MCP server let coding agents read the repo and submit
  proposals under hidden refs. You review them in gitgud; approving stages the files and fills in the
  commit message, or commits right away through `git`, so hooks and signing run.
- **Fast on big repos.** Reads go through [gitoxide](https://github.com/GitoxideLabs/gitoxide)
  in-process; the commit graph is laid out in Rust and drawn on canvas, rows fetched on scroll.
  Opening a 10k-commit repo and showing the first rows takes under 300 ms.

## Features

### Workspace
- **Library** of all your repos: nested folders, drag and drop, smart filters (Uncommitted, Not pushed,
  Locks I hold, Unity projects, Missing on disk), folder scan and rescan, undo / redo.
- **Clone** with progress, `core.longpaths`, LFS progress, and a picker listing your GitHub and
  Bitbucket Cloud repos (through git's own credential helper).
- Repo **tabs** with quick switch (`Ctrl+P`), session restore, live refresh on outside changes.

### History
- **Commit graph** in date or ancestor order, virtualized, with find (`Ctrl+F`) by subject, author,
  hash or ref.
- **Commit, stash and file history** with blame, tags, and a **compare view** between any two
  branches, tags, commits, stashes or the working copy.
- **History editing plan** (`Shift+E`): pick / reword / edit / squash / fixup / drop, reorder by drag,
  `fixup!` / `squash!` applied on open, per-step conflict prediction, a ghost preview in the graph,
  and "Update dependent branches". Quick edits for single commits.
- **Stacked branches** restacked with `--update-refs`, with per-level PR links.

![A commit's message, files and diff next to the graph](docs/screenshots/commit.png)

![Planning a history edit: the steps, a predicted result, and the rewritten commits previewed in the graph](docs/screenshots/plan.png)

### Working copy
- Stage and unstage files, hunks or individual lines; discard undoably.
- Commit with amend, `--signoff`, `--no-verify`, and optional AI-drafted messages through your
  installed coding CLI (Claude Code, Codex, Gemini).
- Stage thousands of files at once (9,000 files: 30 s → 2 s).

### Merge, rebase and conflicts
- Merge, rebase, cherry-pick and revert with **conflict prediction** before anything is written.
- A conflict view with three-column text merge, an arrow per hunk, "use both", pick-a-side for binaries.
- **Unity merge by property**: every change in a prefab or scene as a row, conflicts first, with the
  merged result viewable in 3D. Post-merge integrity check for duplicate `fileID`s and broken references.
- Every step undoable, including a stopped merge or rebase.

![A stopped merge: yours, the result and theirs side by side, an arrow per hunk](docs/screenshots/merge.png)

### Remotes
- Fetch, pull (rebase / ff / divergence strategy) and push (`--force-with-lease`, `--set-upstream`)
  with progress, speed and cancel. Pulls download LFS objects in one batch first, with bytes and time left.
- **Overlap radar**: files you changed that also changed upstream or on main, with a heads-up for the
  ones that won't merge.
- PR links for GitHub and Bitbucket Cloud; remotes editor with one-click HTTPS ⇄ SSH; SSH key
  management (test, generate, assign per host, trust host keys).

### Unity and LFS
- Smart Merge setup in local config, `.meta` auto-pairing, Unity editor lock guard, project setup
  (`.gitignore`, `.gitattributes`, Force Text check).
- LFS locks (on hosts that support them), unlock-on-push, cache prune.
- **Partial LFS**: download only the files the scenes you work on actually use.

### Previews
Side by side, swipe and onion-skin diffs for:

| Kind | Formats |
|---|---|
| Images | PNG, JPG, TGA, PSD (incl. 16-bit), DDS, EXR, HDR, TIFF, with channels, zoom and a diff heatmap |
| 3D | FBX, OBJ, glTF / GLB, Unity meshes, prefabs (nested, variants), scenes, terrain, animated clips |
| Unity | materials, sprite sheets and atlases, animation curves, ScriptableObjects, structural YAML diff |
| Media | audio (lanes, A/B, loudness), video (synced players, frame step, difference scan), PDF |
| Data | CSV / TSV / JSON tables with per-cell diff, fonts (specimen, glyph grid, metrics) |

### Everything else
- Command palette (`Ctrl+K`), shortcut sheet (`?`), plain-English git errors.
- Show in Explorer, open terminal, open in VS Code / Rider / Visual Studio.
- Live CPU / RAM / cache stats; no telemetry.
- In-app updater; light and dark themes.

![The command palette, with the git command behind each action](docs/screenshots/palette.png)

## Install

Download the installer or the portable zip from the
[latest release](https://github.com/HappyRave/gitgud/releases/latest).

- **Windows 10/11 (x64)** with the WebView2 runtime (preinstalled on Windows 11).
- **Git:** your system git is used when it's 2.45.2 or newer; otherwise gitgud falls back to its bundled
  MinGit with git-lfs. You can pin a choice in Settings › Git.

The installer adds `gitgud-cli` to your `PATH` for agents.

## For coding agents

`gitgud-cli` exposes the same core as the app. Agents can read, propose and manage locks, but never
commit, check out, merge, rebase or push.

```powershell
gitgud-cli status
gitgud-cli diff --staged <path>
gitgud-cli log
gitgud-cli propose -m "Fix null check" --why "Crash on empty scene" --path Assets/Scripts/Loader.cs
gitgud-cli proposal <id> --wait
gitgud-cli locks lock Assets/Art/hero.psd
```

Run it as an MCP server over stdio:

```powershell
gitgud-cli mcp --repo C:\path\to\repo
```

Write agent instructions into a repo (Claude Code, Codex, Cursor or generic), optionally with a hook
that turns uncommitted agent work into a proposal when the agent stops:

```powershell
gitgud-cli agent setup --target claude --write --with-hooks
```

Proposals show up in the sidebar inbox and as dashed rows in the graph; approve, request changes or
reject them there. Settings › Coding agents does the same setup from the app.

## Building from source

Requirements: Rust (stable), Node.js and pnpm, git, and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for Windows.

```powershell
pnpm install
pnpm tauri dev
```

Release build: `pnpm tauri build`, or `pnpm package` / `pnpm package:portable` for the signed
installer and portable copy.

To work on the UI without the backend, run `pnpm dev` and open `http://localhost:1420/?mock`
(`?mock=merge` for a conflict).

### Tests

```powershell
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
pnpm check
pnpm coverage
pnpm e2e
```

Core tests run against the real `git` in temporary repos, never a mock. `pnpm coverage` runs the
frontend tests and fails below the coverage floor in `vite.config.ts`. `pnpm e2e` builds the debug app
and drives the real window with Playwright over WebView2. The Rust version is pinned in
`rust-toolchain.toml`; rustup installs it on the first `cargo` command.

### Website

The website lives in `site/` (SvelteKit, static) and deploys to GitHub Pages on every push to `site/`
and after each release. `pnpm dev` in `site/` serves it on port 5180. Its screenshots come from the
debug app on generated demo repos: `node e2e/site-shots.ts`.

## Architecture

```
crates/gitgud-git/    git reads, writes and jobs
crates/gitgud-media/  image, audio, video and font previews
crates/gitgud-unity/  Unity merge, 3D models, partial LFS
crates/gitgud-core/   sessions and library on top of the three above, no Tauri dependency
crates/gitgud-cli/    CLI + stdio MCP server for coding agents, on gitgud-git only
src-tauri/            thin Tauri layer: commands that call gitgud-core
src/                  SvelteKit app (Svelte 5), a thin UI over the commands
e2e/                  real-app tests
```

- **Reads** (status, log, graph, diff, blame) use `gix` in-process.
- **Writes and network** spawn the `git` CLI, so hooks, credential helpers, SSH, signing and your
  config behave exactly as in a terminal. No libgit2.
- Every write goes through one writer per repo and is recorded in the op log; destructive actions also
  snapshot the work tree under a private ref so `git gc` keeps them.

More detail in [`ARCHITECTURE.md`](ARCHITECTURE.md), [`docs/architecture/`](docs/architecture/), [`CLAUDE.md`](CLAUDE.md), and the product spec in [`docs/spec.md`](docs/spec.md).

## Status

Actively developed and used daily on real Unity projects. Windows only for now (22 source files contain `cfg(windows)` paths for Job Objects, WebView2, SSH permissions, process/path handling, and packaging); macOS and Linux ports are deferred.
Not yet supported: history edits over merge commits or the root commit.

## License

[MIT](LICENSE)
