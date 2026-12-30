# 01 — System Overview

gitgud runs as a single desktop process (`gitgud.exe`) hosting a WebView2 UI, plus an optional companion binary (`gitgud-cli.exe`) invoked by terminals and coding agents.

## Runtime Process & Thread Topology

```mermaid
flowchart TB
    subgraph Process["gitgud.exe (Single Instance in Release)"]
        UI["WebView2 Main Window<br/>(SvelteKit SPA, adapter-static)"]
        IPC["Tauri Async Runtime<br/>(commands/* via session_cmd!/library_cmd!)"]
        Block["Tokio Blocking Pool<br/>(with_job_error / blocking)"]
        FastPool["ProtocolPool: fast lane<br/>(4–8 threads, cap 4096)"]
        SlowPool["ProtocolPool: slow lane<br/>(4–8 threads, cap 4096)"]
        DownloadPool["ProtocolPool: download lane<br/>(4 threads, cap 4096)"]
        IOPool["gitgud-io rayon pool<br/>(6 threads)"]
        Keeper["Per-Repo Keeper Threads<br/>(gitgud-keeper)"]
        Watcher["Per-Repo Watcher Threads<br/>(notify + debounce)"]
        Vitals["Vitals Sampler Thread<br/>(2 s active / 10 s minimized)"]
    end

    UI -- "invoke()" --> IPC --> Block
    UI -- "http://gitgud.localhost/*" --> FastPool
    UI -- "http://gitgud.localhost/{image,model}" --> SlowPool
    FastPool -- "needs an LFS download" --> DownloadPool
    SlowPool -- "needs an LFS download" --> DownloadPool
    Block --> IOPool
    Keeper -- "repo-news event" --> UI
    Watcher -- "repo-changed event" --> UI
    Block -- "job / jobs-dropped events" --> UI
    Vitals -- "vitals event" --> UI
```

- **Single instance:** Release builds use `tauri-plugin-single-instance` (a second launch focuses the first window). Debug builds and runs with `GITGUD_LIBRARY` set can run side by side.
- **Graceful exit:** Closing the window (`src-tauri/src/closing.rs`) waits for any active write operation before shutting down; a second close forces exit. On `RunEvent::Exit`, `traffic.json` and `jobs.json` are flushed.
- **Window state:** `tauri-plugin-window-state` persists geometry in normal runs and is disabled when `GITGUD_LIBRARY` is set (E2E isolation).

## Desktop Shell (`src-tauri/`)

| File | Responsibility |
|---|---|
| `src/lib.rs` | App setup, managed state (`Session`, `LibraryStore`, `Vitals`, `PendingUpdate`, `ProtocolPool`), `with_job_error` / `with_job_error_app`, `specta_builder`, URI scheme registration |
| `src/commands/mod.rs` | `session_cmd!` (routes through `with_job_error` returning `JobError`) and `library_cmd!` (routes through `blocking`) |
| `src/commands/{git,jobs,keeper,lfs,library,media,merge,repo,ssh,tools,unity}.rs` | Thin command adapters (~151 registered commands) |
| `src/protocol.rs` | Custom `gitgud://` URI scheme handler with origin check, CSP sandbox, range streaming, `Server-Timing`, and bounded three-lane `ProtocolPool` |
| `src/updater.rs` | Release & Dev channel update checks, downgrade support, portable-build refusal, `JobError`-wrapped `update_install` |
| `src/bindings.rs` | `#[cfg(test)]` contract generator & verifier producing `src/lib/api/bindings.ts` |

### `gitgud://` Custom Protocol

Binary media, 3D models, and large files bypass base64 JSON IPC by streaming over `gitgud://localhost/*` (on Windows `http://gitgud.localhost/*`):

- **Fast lane:** `/file` (byte-range streaming capped at `RANGE_CHUNK = 4 MiB`), `/geometry` (cached packed model buffers, GET/POST capped at `128 MiB`), `/ref` (model-referenced textures/buffers), `/audio` (transcoded WAV for codecs WebView2 lacks, such as AIFF).
- **Slow lane:** `/image` (decode + resize/DDS transcode under `preview_permit`), `/model` (GLB extraction from Unity scenes/prefabs/terrains).
- **Download lane:** requests of either that turn out to need an LFS download, so files already on disk never wait behind one.
- **Backpressure:** Each lane uses `mpsc::sync_channel(4096)` with `try_send`. If saturated, the shell immediately returns HTTP `503 Service Unavailable` with `Retry-After: 1` instead of queuing unboundedly.

## Agent Boundary (`gitgud-cli`)

`gitgud-cli` links **only** `gitgud-git` — it has no dependency on media decoders, Unity 3D/YAML merge, `gitgud-core`, or Tauri.

- **Capabilities:** Read-only repository inspection (`status`, `diff`, `log`, `show`), creating/polling proposals (`propose`, `proposal --wait`), LFS lock management (`locks lock/unlock/list`), and agent setup/hooks (`agent setup`, `agent hook`).
- **Hard restrictions:** Never commits, checks out, merges, rebases, resets, stashes, or pushes.
- **MCP server (`mcp.rs`):** Speaks JSON-RPC over stdio, negotiates `2024-11-05`, `2025-03-26` or `2025-06-18` (`structuredContent` only for the last), drops notifications/cancelled responses, reopens the repo when any git config file it reads changes, and tracks in-flight worker threads with a 2 s `SHUTDOWN_GRACE` on EOF (tools that write are waited for until they finish).
- **Shared repo init:** `open_repo_and_git` in `main.rs` is reused by both CLI subcommands and `mcp::Ctx::open`.
- **Installer co-existence:** `src-tauri/windows/hooks.nsh` renames a running `gitgud-cli.exe` to `.old<N>` during updates so active agent MCP sessions are not killed; a rename failure offers Retry or Cancel, and a silent update stops.
