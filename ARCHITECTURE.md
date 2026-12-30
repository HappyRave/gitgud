# Architecture

gitgud is a Windows-first desktop Git client built with **Tauri 2**, a **Rust** workspace backend (`edition = 2024`), and a **Svelte 5** (runes) frontend. It optimizes for three workloads: fast browsing of large repositories, crash-safe undo/redo over every mutating operation, and Unity/LFS/coding-agent workflows.

## High-Level System Context

```mermaid
flowchart LR
    User["User (Desktop Window)"] --> WebView["SvelteKit Frontend (WebView2)"]
    Agent["Coding Agent (Claude / Codex / Cursor)"] --> CLI["gitgud-cli (CLI & stdio MCP)"]

    WebView -- "tauri-specta IPC (~151 cmds)" --> Tauri["src-tauri (Tauri 2 Shell)"]
    WebView -- "gitgud:// custom protocol (split pool)" --> Protocol["Protocol Server (fast / slow / download lanes)"]
    Tauri --> Core["gitgud-core (Session, Keeper, Library, Hosting)"]
    Protocol --> Core

    Core --> Unity["gitgud-unity (YAML, Smart Merge, 3D, Partial LFS)"]
    Core --> Media["gitgud-media (Image, DDS, Audio, Video, Font, Cache)"]
    Core --> Git["gitgud-git (gix reads, git CLI writes, OpLog, Jobs)"]
    Unity --> Media
    Unity --> Git
    Media --> Git
    CLI --> Git

    Git -- "in-process" --> Gix["gix (gitoxide 0.91)"]
    Git -- "spawn (hooks, auth, signing, LFS)" --> GitCLI["git + git-lfs CLI"]
    Git -- "notify FS watcher" --> Disk["Work tree & .git/"]
```

## Workspace & Codebase Layout

| Layer | Path | Files (non-test) | Purpose |
|---|---|---|---|
| Git engine | `crates/gitgud-git/` | 83 `.rs` | `gix` reads, `git` CLI writes, CSR commit graph, `OpLog`, snapshots, jobs, watcher, LFS, proposals, `.meta` guard |
| Media pipeline | `crates/gitgud-media/` | 13 `.rs` | Bounded decoders for images/DDS, audio (Symphonia), video, fonts (WOFF2/Brotli), tables, `DiskCache`, `open_copies` |
| Unity pipeline | `crates/gitgud-unity/` | 47 `.rs` | DoS-hardened YAML loader, `UnityAssetInfo`, GUID index, 3-way `unity_merge`, Smart Merge, 3D model extraction, `partial_lfs` |
| Application core | `crates/gitgud-core/` | 36 `.rs` (+ 42 integration tests) | `Session`, `Keeper`, `Tasks`, `LibraryStore`, `Hosting`, SSH, clone, launch, vitals (no Tauri dependency) |
| Agent binary | `crates/gitgud-cli/` | 2 `.rs` (+ 1 integration test) | Read/proposal/lock CLI & stdio MCP server (`2024-11-05` to `2025-06-18`); depends on `gitgud-git` only |
| Desktop shell | `src-tauri/` | 19 `.rs` | Tauri 2 host, typed command adapters (`JobError`), bounded split `ProtocolPool`, updater, `bindings.rs` contract test |
| Frontend | `src/` | 374 files (+ 213 Vitest files) | Svelte 5 runes UI, virtualized graph/working-copy lists, Three.js `ModelStage`, lazy viewers |
| End-to-end | `e2e/` | 29 `.test.ts` | Playwright over WebView2 CDP against the real debug binary |
| Website | `site/` | standalone SvelteKit | Static GitHub Pages site with its own lockfile |

## Core Architectural Decisions

1. **Hybrid Git engine — `gix` reads, `git` CLI writes.** Status, log, graph, diff, and blame execute in-process via `gix` for low latency. All mutations and network operations spawn the real `git` / `git-lfs` CLI so hooks, credential helpers, SSH, commit signing, and config behave identically to a terminal. No `libgit2`.
2. **One writer per repo + crash-safe `OpLog`.** Every mutating command passes through `Session::write*`, pausing the file watcher, recording before/after refs, index, and (for destructive ops) scoped work-tree snapshots under private per-worktree refs so `git gc` retains them.
3. **Typed IPC contract.** `src-tauri/src/bindings.rs` exports `src/lib/api/bindings.ts` via `tauri-specta`, collapsing phased `_Serialize`/`_Deserialize` pairs and failing CI on any drift. All `session_cmd!` and job-backed commands return `JobError` so banners link directly to the failing job log.
4. **Domain-isolated crates.** Logic lives in the lowest crate that owns its dependencies: `gitgud-cli` links only `gitgud-git`; `gitgud-media` has no Unity logic; `gitgud-core` has no Tauri dependency. One deliberate exception is `unity_meta.rs` in `gitgud-git` so `.meta` pairing stays atomic with staging/hunk ops without duplicating index logic.
5. **Bounded resources everywhere.** Custom `gitgud://` requests use a bounded split `ProtocolPool` (quick local reads, heavy decodes and LFS downloads each in a lane, returning HTTP `503` when saturated); diff/reversion reads inspect object headers before loading blobs; image/font/YAML decoders enforce explicit byte, pixel, and nesting limits.

## Documentation Index

1. [System Overview](docs/architecture/01-system-overview.md) — Tauri shell, typed IPC, `gitgud://` protocol, `gitgud-cli` & MCP server, multi-repo tabs.
2. [Git Engine & OpLog](docs/architecture/02-git-engine-and-oplog.md) — Hybrid `gix`/`git`, `CacheBag`, CSR `Topology`, crash-safe `OpLog`, snapshots & drift detection.
3. [Unity & Media Pipelines](docs/architecture/03-unity-and-media-pipelines.md) — Streaming YAML, `unity_merge`, `UnityAssetInfo`, `partial_lfs`, bounded media decoders, `DiskCache`, `open_copies`.
4. [Core Session, Jobs & Watchers](docs/architecture/04-core-session-jobs-and-watchers.md) — `Session`, `Keeper`, `Tasks`, `Jobs`, `Watch` & `Coalesced`, `LibraryStore`, `Proposals`, `Hosting`.
5. [Frontend Architecture](docs/architecture/05-frontend-architecture.md) — Svelte 5 runes state classes, virtualized lists, lazy viewers, Three.js `ModelStage`, mock backend.
6. [Security & Invariants](docs/architecture/06-security-and-invariants.md) — Threat model, path/symlink containment, `gitgud://` origin/CSP/range hardening, CLI argument hygiene, supply-chain pinning.
7. [Build, Release & Testing](docs/architecture/07-build-release-and-testing.md) — Cargo workspace & dependency choices, bindings generation, Release/Dev channels, NSIS hooks, test pyramid.

Related docs: [`CLAUDE.md`](CLAUDE.md) (contributor invariants), [`crates/gitgud-git/CLAUDE.md`](crates/gitgud-git/CLAUDE.md) (OpLog internals), [`src/CLAUDE.md`](src/CLAUDE.md) (frontend conventions), [`docs/spec.md`](docs/spec.md) (product spec), [`docs/channels.md`](docs/channels.md) (Release/Dev channels).
