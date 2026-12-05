# gitgud Full Code Review — Execution Handoff

> **Keep updated across commits; delete in Commit 11.** Keep `docs/review-handoff.md` tracked on `main` as a working handoff log until Block 11 finishes, then remove it (`git rm docs/review-handoff.md`) in Commit 11.

---

## 1. Session Context & Baseline

- **Date**: 2026-12-06
- **Baseline HEAD**: `89dd291` (`main`, after pulling `0195d71..89dd291` — 9 commits, 42 files changed, +6,084 / -967)
- **App Version**: `0.6.0` (synced across `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, `crates/gitgud-core/Cargo.toml`, `crates/gitgud-cli/Cargo.toml`)
- **Toolchain**: `rustc 1.100.1`, `cargo 1.100.1`, `node v26.10.0`, `pnpm 12.23.0`
- **Bundled Git/LFS**: MinGit `2.56.1.windows.1`, git-lfs `3.8.1` (`scripts/fetch-bundled-git.ps1`; latest MinGit on GitHub is `v2.56.1.windows.2`)
- **Platform**: Windows 11, PowerShell 5.1 (use `;` instead of `&&` / `||` in shell commands)

### Baseline Verification (All Passing at `0195d71`)

| Check | Result | Notes |
|---|---|---|
| `cargo clippy --workspace --all-targets -- -D warnings` | Pass (0 warnings) | Verified at `89dd291` |
| `cargo test --workspace` | Pass at `0195d71` (not re-run at `89dd291`) | 64 tests in `src-tauri` (`gitgud_lib`), all unit + integration suites in `gitgud-core` and `gitgud-cli` at `0195d71` |
| `pnpm check` | Pass (0 errors, 0 warnings) | `svelte-kit sync && svelte-check --tsconfig ./tsconfig.json` at `89dd291` |
| `pnpm vitest run` | Pass (148 files, 905 tests) | Verified at `89dd291`; baseline stderr: `SshSection.svelte:180` `[svelte] assignment_value_stale`, `TabBar.test.ts` (`isWindowMaximized`), `SettingsModal.test.ts` (`launch_tools`), `page.test.ts` (`graph_row_of`) |
| `pnpm e2e` | Not run in baseline | Windows-only Playwright over WebView2 CDP against debug build |

#### Parallel Commits Reviewed (`0195d71..89dd291`)
9 commits (`add8c3a..89dd291`) landed R17/R18 smart/partial LFS, `LfsFollow` post-pull prompts, and Three.js `.prefab` clay previews:
- **Backend additions**: `partial_lfs.rs` (expanded to 1,528 lines; `PartialState`, `Part`, `Repo::lfs_listing` cache), `scene_watch.rs` (new `UnityScenesWatcher`), `session.rs` (3,128 lines; `checkout_option`, `checkout_options`, `lfs_partial_update`, `lfs_follow_check`), `lib.rs` (5,201 lines; new commands + `UNITY_SCENES` event).
- **Frontend additions**: `LfsDownloadsDialog.svelte` (rewritten to 967 lines, now #1 largest `.svelte` `<style>` at 464 lines), `follow.svelte.ts` (`LfsFollow`), `LfsHeadsUp.svelte`, `partial.ts`, `clay.ts` + `clayCache.ts` + `ClayPicture.svelte`, `graph/checkout.ts`, and `e2e/lfs-follow.test.ts`.
- **Resolved vs remaining**: `29e67ee` avoided WebView2 `OPTIONS` 405 on `POST /clay/{id}` by sending a bare `ArrayBuffer` (root CORS `204` `OPTIONS` fix still needed for `/clay` and `/geometry`), `68056a2` lowered heads-up `z-index` to `19` (still needs `--z-*` alignment with `Dialog`), and the new code adds defects captured below (blocking `lib.rs` commands, static `three` startup bundle regression in `clay.ts`, `scene_watch.rs` lock/case/event bugs, `LfsFollow`/`LfsDownloadsDialog` races, and hardcoded dark styles/undefined `--accent`).

### Working Rules & Invariants

1. **Commit cadence**: Commit directly to `main` after each logical block finishes and passes verification. Concise one-line commit message matching recent `git log` style (imperative summary of what changed). Keep `docs/review-handoff.md` untouched in intermediate commits (`":!docs/review-handoff.md"`), and remove it (`git rm docs/review-handoff.md`) in Commit 11.
2. **Zero regressions**: Keep every feature working identically (or fixed where broken). Add or update unit/integration tests for every bug fix, especially in `gitgud-core`, `gitgud-cli`, `src-tauri`, and Vitest.
3. **E2E DOM/CSS selectors & hooks to preserve** (used by `e2e/*.test.ts`):
   - `.subject .text`, `.label`, `.viewport`, `.exp`
   - `tr.hunk`, `tr.added .text`
   - `li.ghost`, `li.faded`, `li.ghost .tag`
   - `#sec-remotes`, `.badge`, `.path`, `.diffbox`, `.diff-col`, `li .t`
   - `e2e/lfs-follow.test.ts`: `GITGUD_LFS_ASK_ABOVE`, `/Keep only what I use/`, `role="status"` `"Downloaded"`, `role="alert"` `"LFS heads-up"`
4. **Design fidelity**: Preserve all light/dark tokens and motion/reflow behavior from `docs/lab/decisions.md` and `CLAUDE.md` (R5, R13-B, R14, R15, R16). Update `CLAUDE.md` in Block 11 (or inline when a block changes architecture/IPC/module layout).
5. **Coding style**:
   - Rust: `cargo fmt --all`, no `.unwrap()`/`.expect()` on user/file/mutex inputs in production code, `gix` for reads, `GitCli` (`--literal-pathspecs`, `--` / `--end-of-options`) for writes/network.
   - Svelte/TS: Svelte 5 runes (`$state`, `$derived`, `$effect` only for external side effects — never `$state` mutation inside `$derived` or `$derived`-like work inside `$effect`), strict TypeScript (`pnpm check`).

### 3 Open Decisions to Confirm with Max Before Starting

1. **Dependency caps & MinGit bump**:
   - Keep `typescript` at `6.0.3` (`7.0.2` breaks `svelte-check@4.7.9` & `@sveltejs/kit@3.4.1` `^6.0.0` peerDeps).
   - Keep `tauri` on `2.13.0` (skip `3.0.0-alpha.*`).
   - Keep `windows-core` at `0.62.2` (pinned by `webview2-com@0.39.1` — `0.101.0` requires waiting for `webview2-com` or upgrading it when compatible).
   - Confirm bumping MinGit in `scripts/fetch-bundled-git.ps1` from `2.56.1.windows.1` to `2.56.1.windows.2` (and updating `CLAUDE.md` + SHA-256).
2. **Legacy IPC removal**:
   - Confirm deleting redundant `cancel_fetch` command (`src-tauri/src/lib.rs:654`) and `FETCH_PROGRESS` (`fetch-progress`) event (`src-tauri/src/lib.rs:599-635`), both superseded by `cancel_task` / `task-progress` and currently causing double progress dispatch on every fetch tick.
3. **Final E2E verification**:
   - Confirm running `pnpm e2e` after Block 11 (in addition to `cargo fmt`, `cargo clippy`, `cargo test --workspace`, `pnpm check`, `pnpm vitest run`, and `pnpm build`).

---

## 2. Master 11-Commit Execution Checklist

- [ ] **Commit 1**: Dependencies & Three.js `0.170.0 -> 0.187.0` upgrade (`FBXLoader.js` re-patched, `PARSER_VERSION` bumped)
- [ ] **Commit 2**: Off-UI-thread Tauri IPC (`blocking` macro across 156 commands), `src-tauri` module/test split, `images.rs` protocol pool & `updater.rs` fixes
- [ ] **Commit 3**: Complete bottom-left progress bar coverage & `RepoSession` / `CloneTask` concurrency and lifecycle fixes
- [ ] **Commit 4**: Core Git correctness, safety, TOCTOU `write_destructive_with`, `oplog`/`watch` worktree fixes, and CLI option-injection guards (`gitgud-core`)
- [ ] **Commit 5**: Workflows, Proposals, CLI/MCP, Compare/Overlap/Stacks/LFS/SSH/Launch/AI & `library.rs` correctness fixes
- [ ] **Commit 6**: Rust backend performance optimizations (`library.rs`, `prewarm.rs`, `merge.rs`, `oplog.rs`, `graph/`, `model/`, `terrain/`, `app_stats.rs`, `disk_cache.rs`)
- [ ] **Commit 7**: Unity, 3D & Media backend panics, OOM bombs, path traversal, `image` decoders, `unity_merge`, and `unity_yaml` fixes
- [ ] **Commit 8**: Frontend critical bugs, scoped `<svelte:window>` keyboard/modal handling, `TextMerge`/`UnityMergeTable`/`SidePick` fixes, async guards, leaks & UX
- [ ] **Commit 9**: Frontend main-thread performance, in-place `<Graph>` updates, `LayoutMorph`, `FileDiffPane`, `fbxPool`/3D leaks, viewer bugs & list virtualization
- [ ] **Commit 10**: Stylesheet simplification (~2,000+ net CSS lines removed from 9,810), unified `--z-*` layering, `:focus-visible` restoration & dark/light contrast fixes
- [ ] **Commit 11**: Codebase decomposition (`RepoView.svelte`, `api.ts`, shared helpers), dead-code cleanup, `CLAUDE.md` sync & full final verification

---

## 3. Detailed Block-by-Block Execution Spec

### Block 1 — Dependencies & Three.js `0.170.0 -> 0.187.0` Upgrade

**Goal**: Bring every Cargo crate, npm package, and optionally bundled MinGit to latest compatible stable versions, and migrate the 3D pipeline cleanly to Three.js `0.187.0`.

#### 1.1 npm / pnpm Packages (`package.json`)
| Package | Current | Target | Notes |
|---|---|---|---|
| `@tauri-apps/api` | `^2` (2.12.5) | `2.13.0` | `pnpm update` |
| `@tauri-apps/cli` | `^2` (2.12.6) | `2.13.0` | `pnpm update` |
| `@tauri-apps/plugin-dialog` | `^2.8.4` | `^2.9.0` | `pnpm update` |
| `three` | `0.170.0` | `0.187.0` | Exact pin recommended with vendored `FBXLoader.js` |
| `@types/three` | `0.170.0` | `0.187.0` | Match `three` exact version |
| `svelte` | `^5.59.0` | `^5.60.2` | `pnpm update` |
| `svelte-check` | `^4.6.0` (4.7.8) | `^4.7.9` | `pnpm update` |
| `@sveltejs/vite-plugin-svelte` | `^7.1.2` (7.3.1) | `^7.3.3` | `pnpm update` |
| `@sveltejs/kit` | `^2.65.1` (2.70.4) | `^3.5.0` | Major bump: verify `svelte.config.js`, `+layout.ts`, `+page.svelte`, `vite.config.ts` |
| `@sveltejs/adapter-static` | `^3.0.10` (3.0.11) | `^4.0.1` | Major bump paired with `@sveltejs/kit@3.5.0` |
| `vite` | `^8.0.16` (8.3.8) | `^8.4.1` | Required by kit 3 (`^8.0.12`) |
| `vitest` | `^5.1.1` | `^5.1.2` | `pnpm update` |
| `playwright-core` | `^1.65.1` | `^1.65.2` | `pnpm update` |
| `@types/node` | `^26.6.6` | `^26.6.11` | `pnpm update` |
| `typescript` | `~6.0.3` | **Stay `~6.0.3`** | `svelte-check@4.7.9` & `@sveltejs/kit@3.4.1` peer-require `^6.0.0`; `7.0.2` fails peers |
| `pdfjs-dist` | `^6.5.438` | Already latest | — |

*(Note: verify `jsdom`, `@testing-library/svelte`, `@testing-library/jest-dom` compatibility if `@sveltejs/kit@3` pulls transitive changes; run `pnpm outdated` after upgrading to confirm 0 unintended outdated packages.)*

#### 1.2 Cargo Crates (`Cargo.toml`, `crates/*/Cargo.toml`, `src-tauri/Cargo.toml`)
| Crate | Current | Target | Notes |
|---|---|---|---|
| `gix` (`gitgud-core/Cargo.toml:15`) | `0.90` | `0.91` | Check API diffs (index, status, diff, rev-walk, topo sort) |
| `windows-sys` (`gitgud-core/Cargo.toml:42`) | `0.61` | `0.101` | Check Win32 JobObjects/Threading/ToolHelp/Security module paths |
| `sysinfo` (`gitgud-core/Cargo.toml:31`) | `0.40.4` | `0.40.5` | `cargo update` |
| `tauri`, `tauri-build`, `tauri-plugin-dialog`, `tauri-plugin-notification`, `tauri-plugin-updater`, `tauri-plugin-window-state` | `2.12.7` / `2.7.6` / `2.8.4` / `2.8.1` / `2.14.1` / `2.5.0` | Latest `2.x` (`2.13.0`, `2.8.0`, `2.9.0`, `2.5.1`) | Do NOT jump to `3.0.0-alpha.*` |
| `windows-core` (`src-tauri/Cargo.toml:27`) | `0.62.2` | **Keep `0.62.2`** | `webview2-com@0.39.1` depends on `windows 0.62.2` / `windows-core 0.62.2` |
| Transitive crates | — | Latest `Cargo.lock` | Run `cargo update` (~121 crates) |

#### 1.3 Bundled MinGit (`scripts/fetch-bundled-git.ps1`)
- If Max approves: update `$minGitVersion = "2.56.1.windows.2"` and `$minGitSha256` (verify from Git for Windows v2.56.1.windows.2 release), re-run `./scripts/fetch-bundled-git.ps1 -Force`, update `CLAUDE.md:59` (`2.56.1`) and `CLAUDE.md:5` / stack lines if needed.

#### 1.4 Three.js `0.170.0 -> 0.187.0` Migration & Vendored `FBXLoader.js`
1. **`PCFSoftShadowMap` removed in r186** (`src/lib/model/stage.ts:12, 119`):
   - Replace `PCFSoftShadowMap` with `PCFShadowMap`. Tune `key.shadow.radius` if softer shadows are needed.
2. **Bump `PARSER_VERSION`** (`src/lib/model/geometryCache.ts:9`):
   - Change `1 -> 2` so stale `.ggg1` disk-cached geometries parsed under r170 are invalidated.
3. **`PMREMGenerator` / `RoomEnvironment` / `HemisphereLight` changes (r182–r187)** (`src/lib/model/stage.ts:124, 484, 524, 542-543`):
   - `pmrem.fromScene(room, 0.04)` returns a `WebGLRenderTarget` (`WebGLCubeRenderTarget` in r187). Store the target on `ModelStage` and dispose the target itself in `dispose()` (not just `.texture`).
   - Verify `HemisphereLight` specular + `RoomEnvironment` intensity visually against clay/textured materials.
4. **Harden `packScene.ts` reflection** (`src/lib/model/packScene.ts:132, 148-179`):
   - Before writing `target[key] = v` in `apply()`, check property descriptor writability (`Object.getOwnPropertyDescriptor` up the prototype chain) or skip non-writable getters so new read-only properties added in Three r171–r187 never throw `TypeError`. Note `CapsuleGeometry` (`primitive.ts`) renamed `parameters.length` to `parameters.height` in r176 (positional constructor args remain compatible).
5. **Verify `GLTFLoader` private `parser.textureLoader` hook** (`src/lib/model/readScene.ts:102-105`):
   - Ensure `GLTFLoader` in r187 still reads `parser.textureLoader` inside `loadImageSource` and test embedded-texture GLBs.
6. **Check `+Z-up -> +Y-up` automatic FBX conversion added in r184**:
   - Upstream `FBXLoader` in r184 began auto-converting `+Z-up` FBX models to `+Y-up` (plus bind-matrix, rotation-animation, morph-delta, zlib-array fixes). Verify interaction with `src/lib/model/prefab.ts:400-404`, `packFbx.ts` (which extract `mesh.geometry`, `fileScale`, `pivotOffset`), and `src/lib/lfs/clay.ts`.
7. **Re-copy `node_modules/three/examples/jsm/loaders/FBXLoader.js` (r187) to `src/lib/model/vendor/FBXLoader.js` and re-apply all 9 `"gitgud:"` hunks**:
   - Hunk 1 (top of file): Header comment documenting `"gitgud:"` changes.
   - Hunk 2 (imports): `'../libs/fflate.module.js'` -> `'three/examples/jsm/libs/fflate.module.js'`; `'../curves/NURBSCurve.js'` -> `'three/examples/jsm/curves/NURBSCurve.js'`.
   - Hunk 3 (`FBXLoader.parse()`):
     ```js
     const textureLoader = this.textureLoader || new TextureLoader( this.manager ).setPath( this.resourcePath || path ).setCrossOrigin( this.crossOrigin );
     const parser = new FBXTreeParser( textureLoader, this.manager );
     parser.geometryOnly = this.geometryOnly === true;
     return parser.parse( fbxTree );
     ```
   - Hunk 4 (`FBXTreeParser.parse()`):
     ```js
     const images = this.geometryOnly ? {} : this.parseImages();
     const textures = this.geometryOnly ? new Map() : this.parseTextures( images );
     ```
   - Hunk 5 (`FBXTreeParser.parseImage()`): replace `window.URL.createObjectURL(...)` with `URL.createObjectURL(...)` (and track/revoke if upstream r187 still leaks unreferenced blobs — see Block 9).
   - Hunk 6 (`FBXTreeParser.createCamera()`): replace `window.innerWidth` / `window.innerHeight` with `typeof window === 'undefined' ? 1 : window.innerWidth` / `window.innerHeight`.
   - Hunk 7 (`GeometryParser.parse()`): `if ( relationships === undefined ) continue;` (leftover unused geometry without connections).
   - Hunk 8 (`GeometryParser.genGeometry()`): `else { geo.computeVertexNormals(); }` when `buffers.normal.length === 0`.
   - Hunk 9 (`GeometryParser.parseGeoNode()`): guard `if ( geoNode.LayerElementNormal && geoNode.LayerElementNormal[ 0 ].Normals )`.
   - Verify `src/lib/model/vendor/FBXLoader.test.ts` passes all cases.

**Verify Commit 1**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pnpm check`, `pnpm vitest run`, `pnpm build`.

---

### Block 2 — Off-UI-Thread Tauri IPC, Protocol Pool & `src-tauri` Modularization

**Goal**: Eliminate all blocking I/O / `gix` / `git` / CPU / `vswhere` / `sysinfo` work from Tokio async workers, eliminate unbounded OS thread spawning in `gitgud://`, fix `updater.rs` and `open_repo` leaks, and break up the 5,201-line `src-tauri/src/lib.rs`.

#### 2.1 Move 156 Blocking Commands off Tokio Async Workers
Keep only genuinely non-blocking/instant commands direct (`launch_path`, `close_repo`, `graph_row_of`, `cancel_fetch` [if kept], `cancel_task`, `git_install_system`, `open_external_url`, `cancel_clone`, `reveal_path` [once `inside` is fast or move to blocking], `notify`, `recent_timings`, `repo_env_override`).
Move ALL **156 blocking commands** onto `blocking(...)` (including the 4 new `0195d71..89dd291` partial-LFS/checkout commands, which all do blocking git/repo/fs work):
- **Category A (Network / up-to-25 MiB auto-LFS + heavy parse)**: `delete_remote_branch`, `open_version`, `model_info`, `clip_curves`, `video_info`, `data_tables`, `audio_info`, `material_view`, `font_info`.
- **Category B (Repo open, full walks, recursive scans, `vswhere.exe`, `sysinfo`)**: `open_repo`, `refresh_repo`, `graph_find`, `scan_folder`, `library_rescan_folder`, `library_summaries`, `git_inventory`, `git_set_choice`, `git_config_compare`, `tool_diagnostics`, `git_info`, `launch_tools`, `open_terminal`, `open_in_editor`, `app_stats`.
- **Category C (All 53 write commands)**: existing 51 (`stage_hunk`..`propose_from_worktree`) **+ new**: `checkout_option`, `lfs_partial_update`.
- **Category D (32 predictions, diffs, Unity YAML/GUID/grep/property-merge)**: existing 31 (`commit_detail`..`unity_repo_setup_status`) **+ new**: `checkout_options` (runs `edited_paths` + `gix`/branch resolution synchronously on Tokio).
- **Category E (47 sync `gix`/`git`/cache/Library commands)**: existing 46 (`graph_rows`..`library_apply_scan`) **+ new**: `lfs_follow_check` (runs `edited_paths` + LFS cache/disk reads synchronously on Tokio). Also check whether `UNITY_SCENES` event emission needs an unsubscribe/cleanup helper alongside the `watch_unity_scenes` lifecycle.

#### 2.2 Modularize `src-tauri/src/lib.rs` (5,201 lines)
- Extract `mod tests` (2,446+ lines) into `src-tauri/src/tests.rs` (or `tests/`) with shared `TestIpc` repo-bootstrap helpers to eliminate repeated boilerplate.
- Introduce small declarative macros (`session_cmd!`, `library_cmd!`) so standard `Session`/`LibraryStore` IPC wrappers always run on `blocking(...)` by construction, cutting ~1,200+ lines of copy-paste.
- Split commands into domain modules under `src-tauri/src/commands/{repo,git,merge,library,unity,lfs,media,ssh,tools}.rs`.
- Deduplicate `remotes::*` (`lib.rs:890-941`) into one helper; deduplicate `launch_*` (`lib.rs:2017-2068`) and cache `Finder::system()` in `Session`/managed state (with a way to refresh on demand in `launch_tools`) so `open_terminal`/`open_in_editor` stop running `vswhere.exe` synchronously on every click.
- Centralize `app.emit(...)` error logging into one `emit<R, T>(&app, event, payload)` helper (`lib.rs` × 8 + `updater.rs:95`).
- Unify OS opener (`open_external_url` at `lib.rs:1072-1095` and `open_in_default_app` at `lib.rs:1837-1848` — `launch.rs` already owns OS process spawning).
- Move leaked logic from `lib.rs` into `gitgud-core`: `clone_into_library` (`1269-1348`), `fetch_paths` (`1372-1419`), `ssh_overview` remote extraction (`952-964`), `lfs_locks` timestamp/cache update (`1479-1490`), `validate_external_url` (`1055-1069`), and hunk op-log label building (`201-221, 262-274`).
- If Max approves removing legacy duplicates: remove `cancel_fetch` (`lib.rs:654`) and `FETCH_PROGRESS` (`lib.rs:599-635`).

#### 2.3 `src-tauri/src/images.rs` & Custom `gitgud://` Protocol Fixes
1. **Replace `std::thread::spawn` per HTTP request (`lib.rs:2312`)**: Use `tauri::async_runtime::spawn_blocking` (or a dedicated bounded worker pool) so 300 concurrent texture requests never spawn 300 OS threads at once or panic `std::thread::spawn` before calling `responder.respond(...)`.
2. **Cap heavy decode/compress concurrency & cache `available_parallelism()` (`images.rs:101`)**: Use `OnceLock` and cap heavy work (image decode/shrink/DDS) to e.g. `.clamp(4, 8)` so 24–32 core CPUs don't OOM decoding 32 4K PSD/EXRs concurrently.
3. **Separate fast paths from heavy `Turn::take()` (`images.rs:34, 155-238`)**: Fast `/geometry` cache hits/POSTs and small `/file` reads should not block behind heavy texture/BC compression or network LFS smudges.
4. **Poison resilience in `Turn` (`images.rs:103,105,115`)**: Recover from poisoned mutex (`unwrap_or_else(|e| e.into_inner())`) instead of panicking outside `guarded()`.
5. **Eliminate buffer copy in `preview_texture` (`images.rs:249-256` -> `session.rs:1987`)**: Pass owned `Vec<u8>` (or `StoredImage`) instead of `&stored` + `stored.to_vec()`.
6. **Fix `/ref` double-decoding (`images.rs:228-238, 268-292`)**: Decode original bytes once (or cache via `preview_texture` key), instead of `model_ref_bytes` -> PNG -> `compressed_texture` (re-decode PNG) -> `shrink_texture` (re-decode PNG again!).
7. **`POST /geometry` & `POST /clay` bounds & CORS (`lib.rs`, `images.rs:155-171`)**: Cap `POST /geometry` / `POST /clay/{id}` body sizes (e.g. 128 MiB) and answer `OPTIONS` preflight with `204` + CORS headers instead of `405` (the proper root fix beyond `29e67ee`'s bare `ArrayBuffer` workaround).
8. **Measure `Server-Timing` `read` on `/file` & `/audio` (`images.rs:220-227`)**: Wrap with `timed(&mut steps.read, ...)`.
9. **Route `warm_textures` (`lib.rs:1677` -> `session.rs:1935`) through the bounded pool / `Turn` cap**, with cancellation on close/new request so it can't spawn unbounded parallel threads alongside `images.rs`.

#### 2.4 `src-tauri/src/` State & Lifecycle Bugs
- **`open_repo` leak (`lib.rs:92-117`)**: If `session.watch(...)` or `session.watch_unity_scenes(...)` returns `Err`, call `let _ = session.close(id);` (and clean up any started watcher) before returning the error.
- **`fetch_paths` (`lib.rs:1372-1419`)**: Coordinate with `Session::tasks` (or lock per repo root) and support cancellation + progress; collect errors properly.
- **`push_tag` (`lib.rs:1549`) & `delete_remote_tag` (`lib.rs:1562`)**: Run through `Session::run_task` so they have progress, are cancellable, and serialize with `fetch`/`pull`/`push`.
- **`remotes::*` mutations (`lib.rs:895-941`) vs `set_overlap_main_check` (`lib.rs:2128`)**: Emit `REPO_CHANGED` on remote add/remove/rename/set_url (if config changed), and stop emitting a full `REPO_CHANGED` graph/status rebuild just for `set_overlap_main_check`.
- **`app_stats` (`lib.rs:1653`) & `updater.rs` (`73, 86`)**: Recover poisoned mutexes instead of `.expect()`/`.unwrap()`.
- **`updater.rs:84-89` retry bug**: Clone or keep `Update` in `PendingUpdate` (don't `.take()` before `download_and_install` succeeds — only clear on success, or re-restore on failure).

**Verify Commit 2**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pnpm check`, `pnpm vitest run`.

---

### Block 3 — Complete Bottom-Left Progress Bar Coverage & `RepoSession` Fixes

**Goal**: Make every long-running operation visible in the bottom-left progress bar (`StatusStrip.svelte` / `LibraryView.svelte`), support cancellation where backend supports it, and fix all `RepoSession` / `CloneTask` races and leaks.

#### 3.1 Wire Every Missing Long-Running Operation to the Bottom-Left Progress Bar
1. **`LfsDownloadsDialog` & `LfsFollow` (`LfsDownloadsDialog.svelte:195-248, 266, 463`, `follow.svelte.ts:62-125`)**:
   - Rewritten in `e625945` to render local `<LoadingBar>` + `Cancel`, **but still calls `lfsPartialApply` & `lfsPartialUpdate` (`226`) directly via `api.*` without `session.network("lfs", ...)` / `session.task(...)`**, so `StatusStrip` stays blank if the dialog closes mid-run or during `lfsPartialPlan` (`195`) / `lfsPartialUpdate` (`226`) / `checkoutOptions`!
   - Also expose `lfs_partial_save_seen` (or debounce) so `close()` (`223-228`) doesn't call heavyweight `lfsPartialUpdate(repoId, seen, 0)` just to persist `seen`.
   - In `follow.svelte.ts:74-103`, `followStep` adds `downloadKey` to `#told` *before* `download` resolves — if `download` throws or user cancels, re-entering never offers downloads again; only record `#told` after success/user decline. Also route `pull`'s post-follow check errors visibly instead of silent `.catch(() => {})` when triggered by user pull.
2. **`CloneTask` across all tabs (`StatusStrip.svelte`, `RepoView.svelte`, `LibraryView.svelte:415-424`, `+page.svelte`)**:
   - `CloneDialog.svelte:182` promises *"Closing this keeps it cloning"*, yet `cloneTask.running` is only rendered in `LibraryView.svelte`.
   - Render `cloneTask.running` in `StatusStrip.svelte` as well (when `!fetching`, or with a dedicated clone chip + `Show` + `Cancel`) so switching to any repo tab keeps clone progress & Cancel visible in the bottom-left bar.
3. **Repo open (`session.load` in `session.svelte.ts:202-224` & `RepoView.svelte:1799`)**:
   - Include `session.loading` in `StatusStrip`'s `busy` (`busy || session.loading || !!session.rebuilding`) with `working={session.loading ? "Opening repository…" : ...}`.
4. **External refresh (`session.outsideChange` in `session.svelte.ts:180-200`)**:
   - Track `#refreshingCount` / `refreshing = $state(false)` and show `"Refreshing repository…"` in `StatusStrip` when a background/outside `refreshRepo` + `repoState` takes >120ms (LoadingBar already suppresses <120ms flashes via `animation: show 0s 120ms both`).
5. **AI commit message drafting (`RepoView.svelte:1139-1150`)**:
   - Route `aiDraftCommitMessage` through `session.task("Drafting commit message…", ...)` (and add cancellation if AI CLI supports it) or track in `session` so the bottom-left bar shows while waiting 10–30s.
6. **Library strip (`LibraryView.svelte:414-441` & `+page.svelte:217-285`)**:
   - Add a `libBusy: string | null` / `<LoadingBar>` state in `+page.svelte` -> `LibraryView.svelte` strip for:
     - `scanFolder` (`+page.svelte:217-228`) & `libraryRescanFolder` (`230-237`) — also disable Scan/Rescan while scanning so user can't double-trigger.
     - `librarySummaries` (`+page.svelte:261-270`) — show `"Refreshing visible statuses…"` in the Library strip.
     - `libraryLocateRepo`, `libraryApplyScan`, `libraryAddRepos` (`+page.svelte:239-259`, `LibraryView.svelte:111-117`).
   - Upgrade `fetchingMany` (`LibraryView.svelte:425-428`) from plain text to `<LoadingBar label="Fetching visible repositories… {fetchingMany.done} of {fetchingMany.total}" value={fetchingMany.done / Math.max(1, fetchingMany.total)} />` + `Cancel` (if `cancel_fetch_many` added) + keep `fetchingMany` bar up until `librarySummaries` finishes + surface `fetchingMany.error`s cleanly instead of dropping them.
7. **Other long repo operations currently bypassing `session.task()` / bottom-left progress**:
   - `refreshLocks` (`RepoView.svelte:486-494`) -> wrap or surface lightweight indicator + disable Sidebar refresh button while checking.
   - `lfsFetchObject` (`FileDiffPane.svelte:142-148`, `SidePick.svelte:72-88, 146-174`) -> emit byte progress from Rust `lfs_fetch_object` (`task.rs` `LfsDownload`) and/or route through `session.task`/`network("lfs", ...)`, with `Cancel`.
   - `openVersion` (`PreviewCard.svelte:23-30`) -> track pending state, disable button while fetching up to 25 MiB LFS, surface `"Opening file…"` in `StatusStrip`.
   - `unityCheckOpenAssets` (`RepoView.svelte:702-716`) -> surface `"Checking open Unity assets…"` in `session` if >120ms.
   - History plan load & preview (`edits.svelte.ts:49-63`, `PlanEditor.svelte:73-94, 130-140`), `predictMerge`/`predictRebase`/`predictCherryPick`/`predictRevert`/`CompareView` merge check (`CompareView.svelte:163`), `CompareView` initial & reload (`CompareView.svelte:91-120`), `checkoutOptions` (`RepoView.svelte`), `lfsFollowCheck` (`follow.svelte.ts`), `FileHistoryBlame` (`55-96`), `ConflictView`/`TextMerge`/`SidePick`/`UnityMergeTable` (`conflictText`, `conflictSides`, `propertyMerge*`, `unityPostMergeCheck`), `Graph` `graphFindFiles` (`FindBar.svelte:110-138`): expose a non-queue-blocking `session.activity(label, fn)` (using an active read counter `#activities`) so any long read >120ms automatically appears in `StatusStrip`'s bottom-left `<LoadingBar>` without blocking writes!
   - Settings / AppStatsBar / UpdateDialog: ensure modal/popover long actions (`writeCommitGraph`, `lfsPrune`, `clearPreviewCache`, `clearRepoCaches`, `refreshIndex`, `gitUpdateSystem`, `gitCheckRemote`, `sshOverview`/`sshTest`/`sshScanHost`/`sshGenerate`) show `<LoadingBar>` locally when modal blocks strip, and if an operation outlives a closed popover (e.g. `AppStatsBar` Clear), show in `StatusStrip`.
   - `prefetchUpstreamLfs` (`RepoView.svelte:574-576`): yield/cancel cleanly in <100ms when foreground task arrives (avoid 5s stalls).

#### 3.2 Fix Progress Bar & `RepoSession` / `CloneTask` Bugs
1. **Remove double progress dispatch (`RepoView.svelte:1353-1354`)**: Keep only `onTaskProgress` (pair with Block 2 or drop `onFetchProgress` listener).
2. **Pull's `integrate()` Cancel button (`session.rs:1121-1147, 1157-1234`, `StatusStrip.svelte:58`)**:
   - Either keep Pull cancellable only while `TaskSlot` is active (hide `Cancel` or mark `cancellable: boolean` on `Progress` / disable during `"Saving undo snapshot"` / `"Updating files"`), AND catch `cancelTask(id)` errors + show `"Cancelling…"` feedback until the task exits.
3. **Overlapping task visibility (`StatusStrip.svelte:51-61`, `RepoView.svelte:1799-1800`, `LibraryView.svelte:415-428`)**:
   - Never hide an active write (`busy`) or active `cloneTask` or `fetchingMany` silently behind another bar; prioritize or combine cleanly (e.g., show queued write count/label alongside or immediately after `fetching`, don't let stuck/stale `rebuilding` mask `session.working`).
4. **Fix `present()` `graphVersion` regression (`src/lib/repo/session.svelte.ts:66-86`)**:
   - Capture `openedGraphVer` or enforce `if (this.opened && next.id === this.opened.id && next.graphVersion < this.opened.graphVersion)` drop/re-fetch; also sequence `Opened` generation alongside `#readSeq`.
5. **Fix permanently stuck `session.rebuilding` (`session.svelte.ts:82-95`, `GraphOrderToggle.svelte:12-22`, `RepoView.svelte:1343-1350`)**:
   - In `GraphOrderToggle`, revert `prefs.graphOrder` and clear `session.rebuilding` on `setGraphOrder` failure.
   - Do NOT drop `outsideChange` while `busy` (see #6).
   - Return whether order actually changed or always clear `rebuilding` when `present()` completes after `setGraphOrder` settles; track target `graphOrder` rather than naive `> #rebuildFrom`.
6. **Fix `outsideChange()` dropped events & missing `#destroyed` guard (`session.svelte.ts:180-200`)**:
   - If `this.busy` is true when `outsideChange(id)` arrives, set `#refreshAfterBusy = true` and flush `outsideChange` once `#pending` drops to 0 (if `!this.#destroyed && this.current(id)`).
   - Inside `do { ... } while (this.#refreshAgain)` check `if (this.#destroyed || !this.current(id)) break;`.
7. **Fix `load()` backend leak on `present()` throw or reload (`session.svelte.ts:202-224`)**:
   - Wrap `await this.present(next)` in `try/catch`; if `present` throws while `this.opened` was not yet assigned to `next` (or `this.#destroyed`), call `closeRepo(next.id)`. If `this.opened` already existed prior to `load()`, close the prior `opened.id`.
8. **Fix `destroy()` & Rust `Session::close` (`session.svelte.ts:115-166, 226-231`, `crates/gitgud-core/src/session.rs:409-430`)**:
   - Check `this.#destroyed` in `task()`, `enqueue()`, `network()`, and `present()`; clear queued state and stop mutating `notice`/`error` after destroy.
   - In Rust `Session::close(id)`, cancel `self.tasks` for `id` just as `lfs_plans` is cancelled!
9. **Fix `enqueue()` `working` label flash (`session.svelte.ts:98-108`)**:
   - Set `if (this.#pending === 0) this.working = label;` synchronously (or store `{ label }` queue), and reset `this.working = "Working…"` when `#pending` returns to 0.
10. **Serialize `pull` with write queue (`session.svelte.ts:145-166`, `RepoView.svelte:393-403`)**:
    - Gate destructive UI operations (`stage`/`unstage`/`discard`/`commit`/`checkout`/`merge`/`rebase`/`stash`/`undo`/`redo`) when `fetching?.op === "pull"` (or serialize `pull`'s integration through `#queue` / backend `locks.writing` without stalling UI).
11. **Fix `extrasRevision` & hidden-tab deferral gaps (`Sidebar.svelte:290-318`, `RepoView.svelte:520-544, 1053, 1163`)**:
    - Guard `if (revision === 0) return;` in `Sidebar.svelte:290-318` so hidden startup tabs don't fire `branches()`/`stashes()` prematurely.
    - Gate `opLogStats` + `outsideReflog` (`RepoView.svelte:520-544`) on `active` (or `extrasRevision`).
    - Don't bump `session.revision++` wholesale in `pruneOpLog` (`1053`) or `proposeWorktree` (`1163`) when only op-log/proposals changed (refresh `outsideReflog` directly).
12. **Fix `fetchingMany` late-event stickiness (`+page.svelte:272-285, 370, 398`)**:
    - Use `listenWhileMounted` (or track `destroyed` before assigning `stopFetchMany`) and ignore `onFetchManyProgress` when `!fetchingMany` (after `finally { fetchingMany = null }`).
13. **Fix stale `notice` trapping floating strip (`StatusStrip.svelte:44-50, 127-139`)**:
    - Auto-clear `session.notice` after e.g. 5–6 seconds (or track an ephemeral notice timer in `RepoSession` cleared on new notice/destroy) so the floating pill hides cleanly when idle on `< 480px` windows.
14. **Fix `CloneTask` failure leak (`src/lib/clone.svelte.ts:21-35`)**:
    - Move `const stop = await onCloneProgress(...)` inside `try` (or set `this.running = request` after it succeeds, resetting on error in `try/finally`).

**Verify Commit 3**: `cargo test --workspace`, `pnpm check`, `pnpm vitest run` (add Vitest tests for `RepoSession` stale `graphVersion`, `outsideChange` while `busy`, `load()` failure leak, `CloneTask` listener error, `LfsDownloadsDialog` `session.network("lfs", ...)`).

---

### Block 4 — Core Git Correctness, Safety & `session.rs` Concurrency (`gitgud-core`)

**Goal**: Eliminate every panic, data-loss race, symlink/submodule/conflict bug, op-log/watcher worktree bug, and CLI option-injection vulnerability in core git operations.

1. **UTF-8 byte-slice panics on non-ASCII branch/ref names (`crates/gitgud-core/src/session.rs:951, 976, 991`)**:
   - Replace `&target[..target.len().min(7)]` and `&commit[..commit.len().min(7)]` in `reset`, `cherry_pick`, and `revert_commit` with a `short_ref(s)` char-safe helper (`.chars().take(7)` like `take_version:1683`).
2. **Delete/modify conflicts destroyed by `discard()` & misclassified by `versions()` (`worktree.rs:170-175, 284-289`)**:
   - `gix::index::State::entry_by_path` only returns stage 0 or stage 2 (`Ours`). When ours deleted a file and theirs modified it (stages 1 & 3 only), `entry_by_path` returns `None`, causing `discard()` to treat the tracked conflicted entry as untracked and `fs::remove_file` it.
   - Fix: use `index.entry_index_by_path(...)` / `index.entry_range(...)` to detect any stage (0/1/2/3). Also run `git restore` *before* deleting untracked files (so a `git restore` failure doesn't partially delete untracked files in the same batch). Also fix `discard` on a staged-for-deletion file (`index: Some(Deleted), worktree: None`) so it isn't classified as untracked (`NotFound`).
3. **Multi-worktree snapshot data loss (`snapshot.rs:9, 77-147`, `oplog.rs:166-172, 623-626`)**:
   - `OpLog` is stored per-worktree under `git_dir/gitgud/oplog`, while `refs/gitgud/snapshots` lives in shared `common_dir`. Running `Snapshots::sync_kept` from worktree A overwrites `refs/gitgud/snapshots` and drops worktree B's snapshot trees before `git gc --auto`.
   - Fix: namespace snapshot refs per worktree (e.g. `refs/gitgud/snapshots/<worktree-id>` where main is `main` and linked worktrees use their worktree dir name, OR aggregate `kept` trees across all worktrees' `oplog` dirs before updating `refs/gitgud/snapshots`).
4. **Eliminate ~26 TOCTOU `paths` races in `session.rs` (now 3,128 lines; including new `checkout_option` & `lfs_follow_check` save race)**:
   - Add `write_destructive_with(id, action, op_fn)` where `prepare`/`paths` computation runs *inside* `open.locks.writing` (and after pausing the watcher), not before acquiring the lock — including `checkout_option`. Likewise ensure `lfs_partial_download` / `lfs_partial_update` and `lfs_follow_check` read & update `PartialState` (`kept`, `seen`) under `locks.writing` rather than saving outside/unsynchronized.
5. **Preserve property-merge `drafts` across config reloads and failed resolves (`session.rs:311-339, 2137`)**:
   - When `refresh_inner` reloads `Repo` on `.git/config` change (`force_reload`), carry over `drafts` (and reusable caches where valid) to the new `Repo` rather than silently wiping unsaved drafts.
   - In `resolve_property_merge` (`:2137`), only clear `repo.set_draft(path, None)` *after* `write_destructive` succeeds.
6. **Executable bit `100644 <-> 100755` misclassified as `TypeChange` (`repo.rs:291-296`, `diff.rs:285-289`, `stash.rs:408-412`)**:
   - Treat `Blob <-> BlobExecutable` mode changes as `Change::Modified` (matching `git`), reserving `Change::TypeChange` for distinct object types (regular file <-> symlink <-> submodule).
7. **Symlinks & submodules in diffs, worktree ops & op-log (`worktree.rs:290-302, 351-377`, `diff.rs:309`, `oplog.rs:786-821`)**:
   - `worktree_as_git`: detect symlinks (`fs::symlink_metadata`) and read `fs::read_link` bytes (normalized `/` if needed) instead of `File::open` (which follows symlinks or fails on dangling/dir symlinks).
   - `diff.rs:309` & `worktree.rs:302`: allow `is_blob_or_symlink()` (`EntryKind::Link`) and handle `EntryKind::Commit` (submodule OID text) cleanly in `blob_at` / `versions()`.
   - `oplog.rs:786-821` (`worktree_blobs`): use `symlink_metadata`, handle symlinks directly without following, and pass `-z` to `git hash-object -z --stdin-paths` (or handle quotes) so filenames starting with `"` aren't mangled.
8. **Unborn `HEAD` `unstage` failure (`ops.rs:50-57`)**:
   - Pass `-f` (`git rm --cached -f -r -q`) when `HEAD` is unborn so staged files with subsequent worktree edits unstage cleanly (`--cached -f` never modifies the worktree).
9. **`.meta` auto-pairing bugs (`session.rs:1390-1422`, `unity.rs:248-269`)**:
   - Only pair `.meta` twins that actually exist on the *target side* of the operation:
     - `stage`: tracked modified/deleted OR untracked `.meta`.
     - `unstage`: ONLY if `.meta` has staged (`index.is_some()`) changes — never pass an untracked `.meta` to `git restore --staged` / `git rm --cached`.
     - `discard`: ONLY if `.meta` has worktree (`worktree.is_some()`) changes (and do NOT auto-delete an untracked `.meta` when discarding a tracked asset unless requested, or clarify).
   - Guard empty `paths` (`if paths.is_empty() { return Ok(self.opened_of(id)?); }` — don't scan the whole repo or record `"Stage 0 files"`). Guard `".meta"` (`strip_suffix(".meta")` must be non-empty).
10. **Line-level patching (`patch_lines` / `side_hunks_with_patches`) (`worktree.rs:339, 430-436, 470-582`)**:
    - Handle no-newline-at-EOF correctly when only part of a hunk touching the final line is selected (`\ No newline at end of file` must only follow the final line of the reconstructed patch, never precede newly added lines).
    - Fix `is_new` (`worktree.rs:339`): check `v.old.is_none()`, NOT `old.is_empty()` (0-byte tracked files are existing files, not `/dev/null`).
    - Fix `quote()` (`worktree.rs:563-582`): escape `\r` (`\\r`), `\n`, `\t`, etc. inside quoted strings instead of emitting raw control bytes.
11. **Op-log undo/redo reliability (`oplog.rs:222, 252, 259-263, 367-378, 438-456, 731-767, 877, 942-990, 1087`)**:
    - `RefTransaction::set`: emit `option no-deref` only when needed and combine symbolic/non-symbolic ref + `HEAD` updates cleanly (or note sticky behavior of `option no-deref` in `git update-ref --stdin`).
    - Make `move_refs` + `restore_merge_files` resilient (atomic temp+rename for merge files; rollback or minimize split processes).
    - Always call `Snapshots::sync_kept` when entries are dropped/pruned even on non-destructive ops (don't gate on `destructive.is_some()`).
    - Clean up `{id}-before.index` / `{id}-after.index` if `self.save(&entries)?` fails (`:252`).
    - `merge_files`: preserve non-UTF-8 rebase files as raw/base64 bytes, and also capture `rebase-apply/` and `.git/sequencer/`.
    - Detect repo hash kind (`repo.object_hash()`) instead of hardcoding `gix::hash::Kind::Sha1` (`:1087`).
    - `IndexLock::commit` (`:877`): retry `fs::rename` briefly on Windows transient `PermissionDenied` / sharing violation (`ERROR_SHARING_VIOLATION` / `ERROR_ACCESS_DENIED`).
    - `outside_reflog` (`:731-767`): mark gitgud entries unambiguously or filter after fetching more entries (`-n` after filtering), and parse `--date=unix` `%gd` action timestamp instead of `%ct`.
12. **Watcher (`watch.rs:46-80, 107, 116-152, 223` & `session.rs:438-443`)**:
    - Watch `common_dir()/refs` and `common_dir()/packed-refs` (fixes linked worktrees).
    - Add `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `rebase-merge`, `rebase-apply`, `FETCH_HEAD`, `config` to `is_ref_change`.
    - Do NOT drop `Msg::NewTopLevel` while paused; watch top-level folders created via rename/move (`Modify(Name)`), and refresh ignored-dir filter when `.gitignore` changes.
    - Fix `Session::watch` (`session.rs:438-443`) capturing stale initial `Arc<Repo>` (store weak/id lookup or update via `ArcSwap`/Session so old `Repo` + caches are freed on `refresh_inner`).
    - Fix `crates/gitgud-core/src/scene_watch.rs` (`UnityScenesWatcher`, added in `0195d71..89dd291`): (a) match `LastSceneManagerSetup.txt` case-insensitively on Windows + canonicalize/normalize path separators (`path == &routed` fails on case/UNC/separator differences), (b) handle `EventKind::Modify(_)` / atomic temp-file rename in addition to `EventKind::Create(_)`, (c) check whether `LastSceneManagerSetup.txt` already exists when `Library` is created instead of returning `false` on `LibraryCreated`, (d) replace `.lock().expect("watcher lock")` (`62, 92`) with poison recovery (`unwrap_or_else(|e| e.into_inner())`) so panicking doesn't leave the watcher permanently poisoned.
13. **CLI option-injection guards (`--` / `--end-of-options` + leading `-` check)**:
    - `branches.rs:196, 215, 221, 233, 252, 269, 273, 288-297` (including `checkout_remote` `new_ref_name`), `tags.rs:108, 118, 128, 138`, `ops.rs:116`, `remote.rs:190, 364, 380` (also use `refs/heads/{branch}` for `delete_remote_branch`), `remotes.rs:115, 125`, `config.rs:139`, `task.rs:391, 436, 486`, `git_tools.rs:374, 378`.
14. **Other Core Git & Session Fixes**:
    - `cli.rs:242-249` (`non_interactive`): don't override user's `core.sshCommand` with `GIT_SSH_COMMAND="ssh -o BatchMode=yes"` if `core.sshCommand` is configured (or append `-o BatchMode=yes` / only set when unset in git config).
    - `task.rs:507-522` (`uses_lfs_at`): inspect all `.gitattributes` across the tree (or `info/attributes` + git tree check) so nested `Assets/.gitattributes` isn't skipped.
    - `task.rs:400-402, 525-542` & `job.rs:125-136`: retry/ignore transient sharing violations in `remove_partial_packs` after `TerminateJobObject` so `Error::Cancelled` is never masked; run `remove_partial_packs` when `background_refresh` is cancelled; on Unix create process group (`setpgid`) and `killpg` on cancel.
    - `session.rs`: recover from poisoned mutexes consistently (`self.open`, `self.watchers`, `self.previews`, `self.lfs_fetches`, `self.timings`, `self.git`, `self.last_bg_refresh`); serialize `set_repo_identity`, `unity_configure_smart_merge`, `set_overlap_main_check`, `pull --remember`, `agent_setup`, `proposal_request_changes` under `exclusive`; compare repo roots case-insensitively on Windows (canonicalized); key `self.tasks` by repo root/canonical path rather than `id: u32`; key `commit_graph_writes` by `common_dir()` and clean up via Drop guard (even on panic); route `delete_remote_branch`, `push_tag`, `delete_remote_tag` through `run_task`; only stamp `last_bg_refresh` when `start_task` succeeds.
    - `branches.rs:123`: read `FETCH_HEAD` from `git_dir()`, not `common_dir()`; `:182` fix `diff_head_to_oid` file<->dir filter (and check `:232` edge cases); `:113-118` longest remote-prefix match without per-branch format alloc.
    - `stash.rs:36`: lossy UTF-8 reflog read + `git stash list` fallback for `reftable`; `:309-318` check pre-existing conflicts before swallowing `run_stash_apply` failure.
    - `remote.rs:116-133`: honor `branch.<name>.rebase` and explicit `pull.ff=true`; `:253-268` honor `branch.<name>.merge` even when `remote_override` matches configured remote, and respect fetch refspecs.
    - `remote_url.rs:171-174, 271-280`: split authority/path before `rsplit_once('@')`; check `!left.contains('/')` in `scp_parts`.
    - `ops.rs:236-261`: check `refs/heads/` before `refs/remotes/`, include `refs/tags/` and `rev_parse_single`.
    - `config.rs:41, 63, 78, 130`: use `env::temp_dir()` instead of `"."`, use `--unset-all` instead of `--unset`.
    - `git_choice.rs:29-32, 74-80`: use `write_atomic`, fall back to `$HOME/.config` on non-Windows.

**Verify Commit 4**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (add tests for non-ASCII refs, delete/modify discard, multi-worktree snapshots, TOCTOU, unborn unstage, symlinks/exec-bit, line patch EOF, option injection).

---

### Block 5 — Workflows, Proposals, CLI/MCP & Library Correctness

**Goal**: Fix all correctness, security, and race bugs in higher-level git workflows, proposals, MCP/CLI, Library, SSH, Hosting, LFS, Compare, Overlap, Blame, Stacks, Launch, and AI.

1. **`proposals.rs` & `crates/gitgud-cli` (Critical data-loss, traversal, hangs & correctness)**:
   - **`approve_proposal` (`proposals.rs:668-738`)**:
     - Validate every `selected_paths` entry against `prop.files` and repo containment (reject `..` / absolute paths / unproposed files — eliminates arbitrary `fs::remove_file`).
     - Do NOT unconditionally wipe unstaged edits on partially proposed files with `checkout-index -f`! Preserve unstaged changes (e.g., 3-way merge onto worktree or require clean worktree / reapply unstaged patch safely).
     - Handle unborn branch conflict cleanup cleanly without `git reset -q` failing on missing `HEAD`.
     - Ensure `git commit` failure rolls back cleanly without corrupting state, and update proposal JSON status reliably if `update-ref -d` succeeds/fails.
   - **Hunk proposals (`proposals.rs:167-216, 253-313`, `repo.rs:310-315`)**:
     - Include untracked file hunks in `agent_status` and `build_proposal_tree` (matching `AgentStatus` docs at `line 92`).
     - On partially staged files, apply `Side::Unstaged` hunks cleanly against the proper base (`index` vs `HEAD`) or replay correctly into `tmp_idx`.
     - Include `Side` in `assign_hunk_ids` so staged and unstaged hunks never collide on identical IDs.
   - **ID & status RMW races (`proposals.rs:589-612, 653-744, 782-807, 1015-1031`)**:
     - Generate unique proposal IDs using atomic counter / PID / entropy with `create_new(true)` (O_EXCL) — never overwrite on collision.
     - Serialize JSON read-modify-write (`request_changes`, `approve_proposal`, `finalize_close`) via per-repo/proposal file lock.
   - **Broken LFS matcher & worktree check (`proposals.rs:949-959, 1302-1333`)**:
     - Replace `lfs_pattern_matches` with `Repo::lfs_paths`.
     - In `propose_from_worktree`, validate that `worktree_path` actually belongs to `main_repo` *before* creating a proposal inside `wt_repo`, and avoid calling `wt_repo.status()` twice.
   - **Split `proposals.rs` (1,367 lines)** into `proposals.rs`, `agent_setup.rs`, and `worktrees.rs` (keeping public re-exports as needed).
   - **MCP & CLI (`crates/gitgud-cli/src/mcp.rs` & `main.rs`)**:
     - **Path traversal in MCP `diff` (`mcp.rs:152-165`, `worktree.rs:351-377`)**: Validate repo-relative path via `launch::inside` (and reject `..` / absolute paths / `.git/`) before opening disk files in `worktree_as_git`.
     - **MCP 1-hour EOF hang (`mcp.rs:62-92`, `proposals.rs:503-528`)**: Pass an `Arc<AtomicBool>` cancel flag into `wait_for_proposal`; set it on stdin EOF AND on JSON-RPC `notifications/cancelled`; bound worker threads instead of unbounded `thread::spawn`.
     - **`show` rev support (`mcp.rs:189-202`, `diff.rs:250-257`)**: Resolve `HEAD`, branch names, and short commit IDs via `rev_parse_single` instead of `ObjectId::from_hex` only.
     - **JSON-RPC & CLI flags (`mcp.rs:21, 66, 104-106, 167`, `main.rs:29-42, 102-110, 176-180, 278-285`)**: Require `"jsonrpc": "2.0"`; distinguish `"id": null` from absent `id` (`Value` vs missing); reject invalid UTF-8 with `-32700` instead of `from_utf8_lossy`; cap `mcp` `log` `limit`; in `main.rs`, stop global flag loop from eating values of `-m`/`--why`/`--path`, parse `locks unlock --force <path>` cleanly, reject unknown `log` flags, and resolve git root via `repo::open` for `agent setup --write`.
2. **Clone (`clone.rs:99-101, 117-121, 141-160, 182-196`)**:
   - Guard `url` against leading `-` and pass `--` before `[url, &dest_str]`.
   - Do NOT run `git lfs checkout` when `!uses_lfs_at("HEAD")` (fixing failure + deletion of non-LFS repos when `git-lfs` isn't installed).
   - Use `tempfile::NamedTempFile` / `create_new(true)` for `TempProgressFile`; buffer partial lines across reads in `LfsTail::poll_all`.
3. **Merge / Rebase / History Plan / Sequencer (`merge.rs`, `rebase.rs`, `history.rs`, `sequencer.rs`)**:
   - Validate all rev/branch/commit args against leading `-` and use `--` / `--end-of-options`.
   - `rebase.rs:328-340` (`editor.sh`): only match `^(pick|reword|edit|squash|fixup) ([0-9a-f]+)` lines in `done`, quote `$c`, and look up exact commit file (not `"$c"*` wildcard).
   - `rebase.rs:282, 366-390`: only inject `GIT_EDITOR=message_editor()` when running a history plan (never on plain `rebase`/`restack`), clean up `editor.sh`, `sequence.sh`, `todo`, `messages/` in `forget_rebase()`, and check both `rebase-merge` and `rebase-apply` in `rebasing()`.
   - `history.rs:688-711`: place `update-ref` after the entire fixup/squash chain even when `Drop` sits between `Pick` and `Fixup`/`Squash`.
   - `history.rs:629-636 vs 651-663`: check `Action::Squash` consistently in `write_messages` and supply the exact message previewed by `plan_ghosts` for `Reword` + `Squash(None)`.
   - `history.rs:716-756` (`autosquash`): search newest-first (`rposition`), and ignore empty `fixup! ` / `squash! ` targets.
   - `rebase.rs:113` & `history.rs:253`: handle root commits (`--root` / empty tree when `{commit}^` doesn't exist) and avoid unchecked `[..7]` slicing (`124, 262, 310`, `history.rs:156`).
   - `merge.rs:294-319`: refuse `merge_commit` if `self.merge_head()?.is_none()`; create parent dirs before `resolve_with*`; lowercase extension check for `UNITY_YAML` (`line 631`).
   - `sequencer.rs:181-205`: handle multi-commit external cherry-pick/revert stopping on subsequent conflict.
   - Share common conflict/message/ref helpers across `merge.rs`, `rebase.rs`, `sequencer.rs`, and `history.rs`.
4. **LFS & Partial LFS (`lfs.rs`, `partial_lfs.rs`)**:
   - `lfs.rs:447-476`: handle `0` prunable objects in `git lfs prune --dry-run --verbose` (when `matched_oids` is empty, return `(0, 0)` instead of misparsing total local objects!).
   - `lfs.rs:184, 389`: use `common_dir()` in `lfs_cache_stats` & `lfs_info`.
   - `lfs.rs:222, 311, 324, 348`: guard `HostKind::AzureDevOps` alongside `Bitbucket` on lock calls.
   - `lfs.rs:370`: use three-dot `remote_ref...branch` in `locks_in_push`.
   - `partial_lfs.rs` (1,528 lines, expanded in R17/R18):
     - Fix `edited_paths`: add `-z` (avoid C-quoted non-ASCII paths) and `-m` (include merge-commit diffs) to `git log --branches --not --remotes --format= --name-only --no-renames`.
     - Fix `spread`: guard `n == 1` against division by zero (`last / (n - 1)`), validate/clamp `apply` & `update`, and avoid blindly setting `f.on_disk |= f.part != Part::Cloud` in `update` without verifying disk presence.
     - Replace eager `fs::read` in `Walk::read` with size-bounded/streaming reads; use atomic write for `set_fetchinclude` / `save_state` instead of raw `fs::write`.
     - Fix `unity_open` (`Temp/UnityLockfile.exists()`): handle stale crash lockfiles instead of trusting existence alone; keep unquoting YAML scene paths (`219-244`), escaping leading spaces + `\r`/`\t` in `pattern()`/`set_fetchinclude`, running `git lfs pull` / rolling back safely on cancel/fail, resolving worktree vs shared `lfs.fetchinclude` scope, and counting transitive `always_roots` dependencies.
5. **Overlap, Compare, Stacks, Blame, Graph Layout (`overlap.rs`, `compare.rs`, `stacks.rs`, `blame.rs`, `graph/layout.rs`)**:
   - `overlap.rs:239-269, 354`: pass `-m --first-parent` (or compute tree diff against merge-base) so merged PRs on trunk aren't invisible; split `-z` on `\0` without calling `.trim()`; don't hardcode `origin`; don't swallow `merge-base` errors; share `merge_base` helper with `compare.rs`.
   - `compare.rs:154-206, 309-345`: handle symlinks (`120000`) and submodules (`160000`) properly in `take_version` (never `git rm` them!) and `versions()`; handle `U` conflicted entries in `worktree_changes`; don't report untracked files as `Added` when identical in `b_id`.
   - `stacks.rs:103-147, 233-253`: handle amended/rebased lower branches (`needs_restack` via reflog/merge-base/name rather than dropping the stack!), handle same-tip branches, and avoid false positives in `shares_history_above_trunk` at `MAX_ANCESTRY_WALK`.
   - `blame.rs:79, 85`: set `LC_ALL=C` + `--literal-pathspecs` + `--` before rev.
   - `graph/layout.rs:133`: when `i > 0` joins an existing lane, don't overwrite a `Solid` lane's stroke with `Faded` (or downgrade stroke).
6. **Hosting, SSH, Launch, AI (`hosting.rs`, `ssh.rs`, `launch.rs`, `ai.rs`)**:
   - `hosting.rs:200-236, 251, 268, 306, 328`: verify pagination URLs use `https://` and exact same host (`api.github.com` / `api.bitbucket.org`) before attaching `Authorization`; parse RFC 8288 `Link` header properly around `<...>` instead of `header.split(',')`.
   - `ssh.rs:207, 239, 269, 367, 381, 430-488, 546-570, 636-699`: reject leading `-` in `destination`/`host` + pass `--`; write `~/.ssh/config` atomically with `0600`/`0700` permissions on Unix; match `Host` case-insensitively, reject `*` wildcard, insert above catch-all `Host *` if needed; deduplicate `known_hosts` lines; translate MSYS `/c/...` paths in `same_path()`; strip `\\?\` in `posix()`.
   - `launch.rs:95-138, 240, 266, 271-273, 329`: separate `/select,` / strip `\\?\` for Windows Explorer/terminals/editors; resolve symlinks/junctions in `inside()`; support custom editor args & Toolbox v1 Rider path; reap/detach child cleanly.
   - `ai.rs:68-95, 154-181`: add timeout + `Cancel` support to `run_cli`; read bounded prefix of `git diff --cached` instead of buffering entire output; use unique `tempfile::tempdir()` instead of static `env::temp_dir().join("gitgud-ai")`; fix `sanitize_commit_message` stripping outer quotes across multi-word quotes.
7. **`library.rs` State & Races (`155-159, 298, 389, 431, 566-576, 696-754, 1013-1029, 1303`)**:
   - Unify 14 repeated lock/snapshot/save blocks into one `mutate(&self, ...)` helper.
   - Stop storing `cached` and `last_opened` inside undo snapshots (undoing folder renames must not clobber fresh caches).
   - Preserve concurrent `update_cached_locks` updates during `refresh_summaries` (merge fields instead of overwriting `repo.cached`).
   - Normalize `order` after `delete_folder` re-parenting; fix `move_repo` no-op check; preserve custom repo display names in `locate_repo`.
   - In `rescan_folder`, check `.git` directly on subdirectories rather than `gix::discover` climbing into a parent repo.
   - Case-insensitive `should_skip_scan_dir` on Windows; atomic temp+rename for `.json.bak`; reuse `unity::find_unity_root`; deduplicate `reorder_repos_in_folder`/`reorder_folders_in_parent` and `undo`/`redo`.

**Verify Commit 5**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (especially `proposals`, `cli_and_mcp`, `clone`, `merge`, `rebase`, `history`, `sequencer`, `lfs`, `partial_lfs`, `overlap`, `compare`, `stacks`, `library`).

---

### Block 6 — Rust Backend Performance Optimizations

**Goal**: Eliminate redundant `.git/index` parses, full-history walks, `git.exe` process spawns, unnecessary cloning, and slow allocations across `gitgud-core`.

1. **`library.rs`**:
   - Clone only `folders` + `repos` (NOT `undo_stack` / `redo_stack`) in `mutate()` — removes 100× deep-clone on every tab switch/summary refresh.
   - Release `LibraryStore` mutex before running `inspect_repo_summary` in `locate_repo`/`update_cached_locks` and before `save_atomic` I/O where safe.
   - Skip `AppData`, `Builds`, `Windows`, `Program Files` and parallelize/cap `scan_folder`.
2. **`prewarm.rs` (`35-50`) & `worktree.rs` (`361`)**:
   - Build `filter_pipeline` *once* per `prewarm_blobs` batch (passing shared index/pipeline into `worktree_as_git_with`) instead of re-reading `.git/index` + `.gitattributes` N times.
   - Stream blobs directly into `git fast-import`'s stdin instead of holding both `blobs` and a concatenated `stream` buffer in RAM.
3. **`merge.rs::classify` (`620-651`)**:
   - Parse `repo.index_or_empty()` *once* and build a lookup map for all conflicted paths instead of `O(C * N)` re-parsing per conflict.
4. **`model/tree.rs:166` & `image.rs:283, 348`**:
   - Cache `.git/index` snapshot (keyed by mtime/size or per-`Files` instance) instead of calling `index_or_empty()` on every texture/asset in a 3D scene.
5. **`proposals.rs:748-773` (`active_proposal_refs`)**:
   - Pass `&Repo` from callers (`Topology::is_current`/`walk`), and check cheap `refs/gitgud/proposals/*` refs + only read JSONs for refs that exist (avoid reading closed historical JSONs on every graph poll).
6. **`oplog.rs` (`423, 694-705, 814, 1118-1388`) & `session.rs` (`239, 771`)**:
   - Cache top undo/redo labels (or store a tiny `head.json`/index) so `repo_state()` doesn't re-parse the entire multi-MB `log.json` on every read.
   - Store branch diffs or only changed branch tips in `OpEntry` instead of copying all local branches on every entry.
   - Fix `oplog_only_lfs_bytes` (`unreachable_lfs`) to avoid walking full repo history repeatedly whenever any discarded LFS object exists (e.g., check `HEAD` / active tips / cache per OID or stop early / avoid invalidating on unrelated `.git/index` mtime).
   - Use `HashSet` instead of `present.contains(&p.as_str())` (`O(N^2)`) in `oplog.rs:814`.
   - In `restore_to` (`session.rs:771`), load `log.json` once and batch without per-step redundant parse/`fsync`.
7. **`session.rs` (3,128 lines; e.g. `340, 348-388, 1159, 1196, 1392-1416, 2424`)**:
   - Don't call `self.refresh(id)` twice on `pull` (`integrate` -> `write_destructive` already refreshes), and avoid running uncached `edited_paths` on every `lfs_follow_check` / `checkout_options` call.
   - Trigger `keep_commit_graph` only when commits/refs actually changed (skip on clean/dirty WIP toggles).
   - Skip `with_meta_partners` when the repo is not a Unity repo.
   - Prune `self.lfs_fetches` entries after download finishes instead of retaining every OID mutex until `close(id)`.
8. **Eliminate redundant rev-walks & `git.exe` spawns**:
   - `branches.rs:78-82`: short-circuit `count_only_in` immediately when `tip == other` (`0, 0`).
   - `remote.rs:276-307`: combine `push_info` ahead/behind rev walks into 1 pass.
   - `stacks.rs:49-60, 103-115`: release `self.stacks` mutex during computation and optimize ancestor checks (single walk / topological bounds instead of `O(N^2)` full walks).
   - `remote.rs:116-133`, `remotes.rs:30-90`, `config.rs:40-51, 130-137`: read config via `gix().config_snapshot()` instead of spawning `git config`; remove double failing `git config --unset` spawn.
   - `git_tools.rs:55-66, 362-387`: reuse already-probed `GitInstall` in `inventory` instead of re-spawning `git --version`; avoid 3 extra local `git` spawns in `check_remote`.
   - `watch.rs:47, 80, 223`: compute ignored top-level dirs once (reusing one `.git/index` load).
9. **Graph & Diff & Cache & Hosting & AppStats**:
   - `graph/topology.rs` & `graph/mod.rs`: share `ids`/`parents`/`labels` with `Arc<History>` instead of duplicating arrays; add `HashMap<ObjectId, usize>` for `O(1)` `row_of`; bound `Repo::changed_paths` (LRU / max entries) and clear in `clear_caches()`; cache lowercased commit text or use ASCII case-insensitive search in `Graph::find`; read only `limit` commits in MCP `log` without building the full repo `Graph`.
   - `diff.rs`: enforce a sensible file-size/line limit for `text_hunks` so multi-MB generated/minified files don't hang histogram diffing.
   - `app_stats.rs:53-72`: refresh PIDs/parent PIDs only, walk the process tree for descendants of `gitgud` PID, and read names/CPU/RAM only for those few descendant processes.
   - `disk_cache.rs:186-193` & `caches.rs`: stop opening files `write(true)` to call `set_modified` on every hit (throttle LRU touch, e.g., only if >1h old, or avoid write-handle contention on Windows); expose `DiskStats.geometry` in `CacheStats` / `RepoCache` (`caches.rs`).
   - `hosting.rs:299-330`: fetch Bitbucket workspaces in parallel (bounded) instead of sequentially.
   - `ssh.rs:202-218, 312-320`: cap parallel `ssh` / `ssh-keygen` subprocesses (e.g. 4–8).
10. **Unity / Terrain / 3D / Media Hotspots**:
    - `model/terrain.rs:69-107` & `terrain_glb.rs:198-210`: check `DiskCache` *before* decoding `TerrainData`; decode layer textures directly to RGBA without PNG encode->decode round-trip; sample each alpha map once per pixel for all 4 channels instead of 4×.
    - `model/serialized.rs:503, 530-534`: precompute child slices per type-tree node; read `SInt16` heightmaps directly into `Vec<f32>` instead of `Vec<f64>`.
    - `preview.rs:60-78`: stream file in 64 KB chunks to count `\n--- !u!1 &` instead of reading entire 200 MB `.unity` scenes into RAM.
    - `model/guids.rs:146-157` & `model/tree.rs:340` & `guids.rs:125`: release `meta_blob_guids` mutex during rayon `read_guids()` I/O; use LRU eviction for `listings` and `tree_guids`.
    - `unity_merge/mod.rs:177-246` & `draft.rs:42-48`: avoid double `Engine::merge` in `merge()`, avoid discarding merge tree in `analyze()`, cache parsed 3-way stages per active conflict so `draft_merge` doesn't re-parse from disk on every checkbox click.
    - `unity_yaml.rs:1343`: scan only the newly appended line slice in `continued()` (`O(L)` instead of `O(L^2)`).
    - `model/mesh_asset.rs:94-140, 268-293`: extract `_typelessdata` and `m_IndexBuffer` without full `yaml_rust2` parse; preallocate `hex()` output (`with_capacity(s.len() / 2)`) with direct nibble decoding.
    - `model/curves.rs:110, 145-157, 266-271, 311-315`: use a `HashMap` for `O(T)` track dedup, parse `vec3` once per key, and unwrap angles in `O(1)` using `round`/`floor` math instead of `while` loops.
    - `model/cache.rs:28-50` & `model/mod.rs:256-268, 317, 399-412, 579-622` & `prefab.rs:246-248` & `anim.rs:221-225`: switch `InfoCache` to `HashMap` + LRU storing `Arc<ModelInfo>` (no deep clone on hit!); fix `inline_source` eviction accounting and drop failed empty slots; skip building `Index` in `drop_lower_lods` when no `LODGroup` exists; reuse `PrefabBuilder::metas` in `used_model_infos` and cache `.fbx.meta` in `controller_clips`; break out of `clip_users` once `MAX_USERS` is reached.
    - `font.rs:152`: return `Cow<[u8]>` from `unwrap_web_font` to avoid copying plain TTF/OTF/TTC files.
    - `image.rs:681, 834-852` & `session.rs:1945-1949`: avoid 4-plane allocation for 1-channel PSDs; parallelize `tonemap_rgba32f_to_rgba8` with rayon; stop reading `stored_image` twice in `warm_textures`.
10. **Partial LFS (`partial_lfs.rs` — 1,528 lines)**:
    - Mitigate `Repo::lfs_listing` cost (`listing_key` uses HEAD+index OID; skip redundant `git lfs ls-files` re-runs on unrelated WIP changes and verify `checked_out` pointer content/hash instead of `m.len() == size` alone).
    - Cache/invalidate `follow_key` rather than spawning `edited_paths` (`git log --branches --not --remotes ...`) on every call, and avoid redundant per-asset traversals in `alone`.

**Verify Commit 6**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (including ignored perf sanity checks where appropriate).

---

### Block 7 — Unity, 3D & Media Backend Safety & Correctness

**Goal**: Eliminate every panic, integer overflow, infinite loop, memory bomb, path traversal, and format/merge correctness bug in Unity, 3D, image, audio, video, font, and table parsers.

1. **Path traversal & `.git` guard bypass in `local_file` (`preview.rs:86-100`, `worktree.rs:380-389`)**:
   - Validate `path` (reject `..`, rooted paths, `.git` components) in `Repo::local_file` *before* touching `self.root().join(path)` for `Version::Worktree`.
2. **Font parser panics & OOM (`font.rs:74-80, 179-219`)**:
   - Fix `numTables == 0` underflow (`font.rs:214-219`): reject `num_tables == 0` (or guard `n * 16` / `pow * 16` cleanly).
   - Fix WOFF1 OOM bomb (`font.rs:186-209`): enforce `comp <= orig`, cap total compressed + uncompressed bytes, validate `offset + comp <= bytes.len()`, and don't `Vec::with_capacity(orig)` before checking bounds/decoding.
   - Replace `points: Vec<u32>` with a fixed 139 KB bitset (`[u64; 17_408]`) for Unicode `0..=0x10FFFF` so duplicate `cmap` subtables cannot OOM.
3. **Video MP4/MOV box overflow & `tkhd` (`video.rs:60-82, 135-139`)**:
   - Use `checked_add` for `pos + size` (`pos.checked_add(size).is_none_or(|end| end > len)`) and ensure `size >= hdr` (reject `size == 0` or overflow).
   - Read `tkhd` width/height from ISO BMFF fixed offsets (76/80 for version 0, 88/92 for version 1) with bounds checks.
4. **Audio `decode` & `to_wav` panics/OOM (`audio.rs:59-76, 142-193`)**:
   - Guard `channels == 0` or unsupported rates; separate one-time `blocks` initialization from `EbuR128::new` so `blocks` isn't wiped on packet 2 when `meter` is `None`.
   - Compute `peak_dbfs` directly from decoded samples even when `EbuR128` fails.
   - Check `data_len` and `channels` arithmetic in `to_wav` (`checked_add`, `u16::try_from`, cap max decoded PCM frames/bytes so corrupt/huge audio cannot OOM).
5. **Unity binary `SerializedFile` & `TerrainData` (`model/serialized.rs:311, 318, 374, 446, 538-548`, `model/terrain.rs:164`, `terrain_glb.rs:38-39`)**:
   - Check `r.pos == before` on *every* array iteration `i >= 0` (`serialized.rs:538-548`), not just `i == 0`.
   - Use checked math for `level + 1` (`u8`), `data_offset + start` (`u64`/`i64`), `node_count * record`, and `width * depth` (`terrain.rs:164`).
   - Read 16-byte `script_id` whenever `script_type_index >= 0` (format 17+), not only `class_id == 114`.
   - Reject `NaN`/`Inf`/zero terrain `scale` in `terrain_glb.rs:38-39`.
6. **Unity `Mesh` `.asset` (`model/mesh_asset.rs:133, 170, 252, 355`, `model/yaml.rs:96-103`)**:
   - Use `checked_mul`/`checked_add` for `strides` and `at.div_ceil(16) * 16`.
   - Parse `m_VertexCount`, `firstByte`, `indexCount`, `offset` as `u64`/`usize` (not `f32`, which corrupts offsets > 16 MB).
   - Handle `m_VertexCount == 0` safely without emitting `[f32::MAX; 3]` / `[f32::MIN; 3]`.
   - Reject `"NaN"`/`"inf"` in `yaml::num` (`model/yaml.rs:100`) and check `is_finite()` in `material.rs::hex` (`437`).
7. **Prefab override panic, DAG node cap & `Yours`/`Theirs`/`Draft` 3D preview (`model/prefab.rs:634-663, 711-725, 843-848, 953-961`, `model/tree.rs:163-170`)**:
   - Never apply `axis_ix("w")` (`Some(3)`) to `[f32; 3]` (`m_LocalPosition`/`m_LocalScale`) — bounds-check axis index against target slice length.
   - Add a total expanded-node cap (e.g. 100k nodes) alongside `MAX_DEPTH = 12` to stop exponential DAG blowups.
   - Allow `Files::key` (or content-hash fallback for `Yours`/`Theirs`/`Draft`) so 3D merge preview can resolve external `.asset` / nested prefab inline meshes instead of turning them into `MeshRef::Missing`.
8. **Tables (`table.rs:99-117, 183-226, 308`)**:
   - Enforce `MAX_ROWS` and `MAX_COLS` *during* CSV/JSON/ScriptableObject parsing, not after allocating all rows/columns (preventing sparse-JSON OOM).
   - Fix `sniff_delimiter` (`99-117`) to prefer `b','` on ties (`max_by_key` picks last on tie -> fix tie-breaker).
9. **Images & DDS (`Cargo.toml:16`, `image.rs:41-43, 113-175, 341-372, 518-542, 771`, `gpu_texture.rs:11-16, 61`)**:
   - Enable `webp`, `bmp`, `gif`, `ico` features on `image` crate (`Cargo.toml:16`) so `shrink_uncached`, `bc_dds`, and `terrain_glb` decode them.
   - Check image header dimensions against `MAX_PIXELS` *before* full decode in `shrink_uncached` and `bc_dds`; also check `surface.depth` (reject/cap 3D volume DDS) in `decode_dds_to_png`.
   - Treat `max == 0` as native (no shrink) in `shrink_image`/`bc_dds`, matching `terrain_glb`; use checked multiplies in `gpu_texture.rs:15, 61`.
   - Fix TGA color map offset (`image.rs:518-542`): ignore `cmap_len * cmap_entry_bytes` when `color_map_type == 0`, and reject `image_type == 2` with `bpp == 8`.
   - Fix `SHRUNK` eviction (`image.rs:113-157`): don't wipe the map out from under in-flight slots, and bound `None` cache entries too.
   - Fix `ignored_on_disk` (`image.rs:341-372`) when `.gitignore` contains negated rules (`!dir/file`).
10. **`InfoCache`, `Guids::path`, `material.rs`, `model/mod.rs`**:
    - `model/cache.rs:40-43, 70-72`: check `generation` for *all* `from_disk > 0` entries in `put()`, and bump `generation` in `clear()`.
    - `model/guids.rs:87-94`: verify `p.meta`'s GUID matches at the target commit before returning a path from the worktree `GuidIndex`!
    - `model/material.rs:470-487`: use checked math in `source_queue` and strip HLSL/ShaderLab comments before scanning `"Queue"`.
    - `model/mod.rs:433-448` (`files_naming`): support `Version::Yours`/`Theirs`/`Draft` instead of falling back to worktree `git grep`.
11. **`unity_merge/*` correctness fixes**:
    - `unity_merge/mod.rs:115-124, 226` & `tree.rs:370` & `engine.rs:441`: validate balanced quoting over the full string in `quoted(q)`, reject `\r`, and quote empty custom values `""` in flow maps.
    - `unity_merge/objects.rs:37-44` & `engine.rs:539-546`: require `guid` absence in `ref_in` so external asset refs aren't matched as local doc IDs, and pick `ti`/`oi` according to `self.version[&doc]` (not always `oi.or(ti)`).
    - `unity_merge/engine.rs:64-70, 712-719`: key `m_AddedGameObjects`/`m_AddedComponents` by `addedObject` `fileID` so `insertIndex` changes don't duplicate entries.
    - `unity_merge/mod.rs:303-320, 363-368`: don't route `m_Modifications` rows through `is_ref_list` (which always uses Yours' scene and substring-matches `"fileID: "`).
    - `unity_merge/tree.rs:258-330` & `engine.rs:370-397`: add parser depth limit (e.g. 64) and handle duplicate YAML keys without corrupting entries.
    - `unity_merge/inputs.rs:72-86`: set `lfs = true` only when `ours` or `theirs` (the resolving sides) is LFS, not when only `base` was LFS.
12. **`unity.rs` & `unity_yaml.rs` fixes**:
    - `unity.rs:401-446`: resolve LFS pointers before invoking `UnityYAMLMerge`; use unique temp directory (`tempfile::tempdir()`) instead of fixed `.git/gitgud/smart-merge`; remove unused `p_ours`.
    - `unity.rs:131`: test actual OS lock on `Temp/UnityLockfile` (not just `.exists()`).
    - `unity.rs:310` (plus `material.rs:118,124`, `terrain.rs:130`, `scriptable.rs:54`): replace `trim_end_matches` with `strip_suffix`.
    - `unity.rs:248, 295, 333-360`: handle folder `.meta`s and fix `CaseMismatch` against index/worktree rather than `read_dir`; `657-693` discover custom/non-Windows Unity Hub paths and sort versions numerically.
    - `unity_yaml.rs:213-280, 799-835, 1249, 1281`: prevent symlink cycles in `walk_metas`, scan `Packages/` for GUIDs too, fix `{...}` nested/quoted brace scanning in `check_file_integrity`, include `guid` in `Modification` key.
13. **Media/YAML deduplication**:
    - Deduplicate `worktree_unity_diff` -> 1-line call to `unity_diff_of` (`unity_yaml.rs:679-759`), shared BE/LE binary reader helper (`font.rs`, `video.rs`, `image.rs`, `serialized.rs`, `mesh_asset.rs`), shared fast PNG encoder (`image.rs`, `terrain.rs`), shared recursive JSON/ScriptableObject flattener (`table.rs`, `scriptable.rs`), and drop redundant calls in `model/mod.rs:524` & `material.rs:211`.

**Verify Commit 7**: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (add regression tests for crafted WOFF1/MP4/Audio/Serialized/Terrain/Mesh/Sparse-JSON/TGA/Prefab-override/UnityMerge inputs).

---
### Block 8 — Frontend Critical Bugs, Keyboard/Focus, Svelte 5 Hygiene & UX

**Goal**: Fix all background-tab keyboard/data corruption bugs, `TextMerge`/`UnityMergeTable`/`SidePick`/`PlanEditor`/`Graph`/`ConflictView` state bugs, async stale-race guards, timer/listener leaks, Svelte 5 reactivity anti-patterns, silent errors, and focus/modal UX defects.

#### 8.1 Scope All `<svelte:window onkeydown>` Handlers to Active Tab + Top Modal Stack
Background tabs stay mounted via `.view.off { display: none }` (`src/routes/+page.svelte:459-474`):
1. **`WorkingCopy.svelte:253-318, 321` + `RepoView.svelte:1724`**: Pass `suspended={suspended || !active || dialogOpen}` into `WorkingCopy` (fixes background-tab `A` / `Space` / `Backspace` / **`Shift+Backspace` unconfirmed discard** when `document.activeElement === document.body`).
2. **`ProposalView.svelte:82-127`**: Accept `active` / `suspended` (and verify focus is inside `ProposalView` or detail pane is active) so `Ctrl+Enter` approve, `Ctrl+Shift+X` reject, `Ctrl+Shift+R`, `ArrowUp/Down`, and `Space` cannot fire from hidden tabs, behind modals, or while Graph is focused.
3. **`TextMerge.svelte:161-191`**: Gate `<svelte:window onkeydown>` on `!suspended` (passed from `ConflictView` -> `RepoView` `!active || suspended || dialogOpen`).
4. **`SidePick.svelte:124-177`**: Gate `<svelte:window onkeydown>` (`1`, `2`, `M`) on `!suspended`.
5. **`UnityMergeTable.svelte:255-301`**: Gate `<svelte:window onkeydown>` (`1`, `2`, `E`, `R`, `ArrowUp/Down`, `Ctrl+Enter`) on `!suspended` AND ignore keys when focus is inside `<ModelViewer>` (`result` pane).
6. **`CompareView.svelte:187-199`**: Gate `<svelte:window onkeydown>` on `!suspended`, check `inTextField(event.target)` (includes `textarea`, not just `HTMLInputElement`), and close `fileMenu` / `RefPicker` before closing `CompareView` on `Escape`.
7. **`Dialog.svelte:41-49`**: Gate `Escape` on `!suspended` / top-of-modal-stack so hidden-tab `RepoDialog`s don't close on Tab 2's `Escape` and stacked modals (`UpdateDialog` over `RepoDialog`) close one at a time.
8. **`+page.svelte:85-87, 311-334, 563-565`**: Include `!!updates.offer` in `appModalOpen`; disallow `Ctrl+K`, `Ctrl+,`, `Ctrl+P` from stacking over `ScanFolderDialog`, `CloneDialog`, or `UpdateDialog`.
9. **`LibraryView.svelte:174`**: Bail early in `onKeydown` when `menu || more` is open (so `Delete` doesn't delete a repo behind an open context menu; `Escape` closes the menu).

#### 8.2 Critical Component State & `{#each}` Key Bugs
1. **`TextMerge.svelte:63-81, 269`**:
   - Track `loadedKey = `${repoId}:${path}``; clear `text = null`, `picks`, `unfolded`, `editing`, `current = 0` immediately whenever `repoId` or `path` changes (only keep `picks` across `revision` refreshes of the *same* file when `t.chunks.length === text.chunks.length`). Never leave File A's Save button active while File B loads.
   - Line 269: handle toolbar button `onmousedown={(e) => e.preventDefault()}` (or commit edit cleanly without shifting `current`) so clicking a toolbar button while editing doesn't trigger `onblur={finishEdit}` first and act on the *next* conflict.
2. **`UnityMergeTable.svelte:73, 101-131, 165-189, 219-228, 340-353, 426, 508-537`**:
   - Close `resultOpen = false` (or gate `<section class="result">` on `has3d && resultOpen`) when switching to a non-3D `.mat`/`.asset` file.
   - Clear `merge`, `check`, `checkError`, `building`, `buildError` and bump `buildSeq` immediately when `repoId`/`path` changes (and pass a stale token into `buildResult()`).
   - Render a Rebuild/Retry button when `buildError` occurs even if `since === 0` (`514-522`).
   - Autofocus the inline edit `<input>` when `startEdit()` (`219`) runs.
   - Force/pass `"changes"` shading (or clarify legend) when opening `"Result in 3D"` so merge-source tints are visible as documented at line 531.
3. **`SidePick.svelte:72-88, 98-116, 146-159`**:
   - Clear `sides = null` when `repoId`/`path` changes; add stale guard across `loadOffer`, `fetchForMerge`, `runInlineFetch`.
   - Call `loadOffer()` after `fetchSide()` succeeds; bump `fetchRev` and reload `sides` after `fetchForMerge()` succeeds; remove unused `which` at line 147.
4. **`LfsDownloadsDialog.svelte` (rewritten to 967 lines in `e625945`)**:
   - Guard preset/scene/keep toggles, `send()`/`run()`/`choose()`/`close()` (`223-228`), and local `Cancel` buttons (`266, 463`) against overlapping `lfsPartialPlan` / `lfsPartialUpdate` / `lfsPartialApply` runs.
   - Fix `411` space-key handler scrolling the viewport unintentionally, and memoize the inline `.filter(...)` at `454`.
5. **`PlanEditor.svelte:72-94, 110, 130-140`**:
   - In the `planPreview` `$effect` cleanup (`line 93`), bump `request++` (or set `let cancelled = true`) so unmounting/cancelling `PlanEditor` never lets an in-flight preview populate `edits.preview` with stuck ghost rows.
   - Show `"… and N more files"` when truncating `.slice(0, 5)` at `line 110`.
   - Add stale guard in `showConflict` (`130-140`).
6. **Duplicate `{#each}` keys causing Svelte 5 `each_key_duplicate` crashes**:
   - `Graph.svelte:431`: key by `` `${label.kind}:${labelText(label)}` `` (fixes same-name branch + tag crash).
   - `ConflictView.svelte:280`: include index or full unique key `` `${issue.path}-${issue.kind}-${issue.fileId ?? ""}-${issue.detail}-${i}` ``.
   - `UnityDiffView.svelte:100, 104, 115`: include index fallback in `{#each}` keys on malformed Unity YAML with duplicate fileIDs/keys.

#### 8.3 Missing Async Stale Guards & Leaked Timers/Listeners/Sets
- **Add generation/current/unmount guards to**:
  - `src/lib/plan/edits.svelte.ts:49-63, 129-154` (`HistoryEdits.open` + `rename`, and call `focusGraph()` on early return at `:143`)
  - `RepoView.svelte:675-690` (`keepDetail` rejection handler: check `selectedCommit === commitId && session.current(id)`)
  - `RepoView.svelte:1119-1121` (`rejectProposals` fallback `proposalsList` catch + `session.current(id)`)
  - `RepoView.svelte:702-716` (`guardAssets`: re-entrancy/stale guard)
  - `CompareView.svelte:83-89, 123-138, 352-360` (`readBranches`/`Tags`/`Stashes` stale guard, `predictMerge` check `a.rev === aRev && b.rev === target`, `"Take B's version"` use `compared.b` not live `b.rev`)
  - `src/lib/lfsFetch.svelte.ts:11-30` (`SideFetches`: bump `#gen` in `reset()` and ignore stale `run()` results)
  - `RemoteRepoList.svelte:24-31` (generation guard)
  - `RemotesSection.svelte:32-49` (reload/show partial state if one of multi-step remote saves fails)
  - `LibraryView.svelte:95-109` (only mark `refreshedOnce` after `onrefreshsummaries` resolves; allow retry on failure and prune removed paths)
  - `RepoView.svelte` `checkoutRow`: add a stale-request guard on `checkoutOptions` so switching graph rows or closing doesn't open stale checkout options
  - `follow.svelte.ts` (`LfsFollow.check`): add a `#seq` request guard to discard stale async `lfsFollowCheck` results and ensure cleanup on teardown
- **Clean up leaked timers, listeners & stale Sets**:
  - `TabBar.svelte:209`: return `() => clearTimeout(timer)` from `$effect.pre`.
  - `src/lib/commitMessages.ts:10`: provide `clearDraft(repoId)` called from `RepoSession.destroy()`.
  - `ConflictView.svelte:82-88`: clear `sidePickOnly`, `rawYamlMode`, `unparseableUnity`, `propertyMode` when `repoId` changes or rebase step/seq changes.
  - `Sidebar.svelte:137, 320, 442`: reset `remotesShown` on repo change/collapse; prune `picked` whenever `proposals` list updates (so `picked.size > 0` never permanently breaks `selectedProposal` highlight!).
  - `StatusList.svelte:65, 92`: reset `shown` map on repo/major status clear; observe `nearView` against the `.body` scroll container root (`root: bodyEl`) instead of browser viewport.

#### 8.4 Svelte 5 Reactivity Hygiene & Error Handling
- **Stop mutating `$state` inside `$derived`**:
  - Refactor `Hold.at()` + `settleLayout` + `closingFindW` + `TabBar` `chipOpen`/`count` out of `$derived` side-effects (`RepoView.svelte:186-187, 211-217, 231-232`, `TabBar.svelte:161-175`, `Graph.svelte:378-381`, `LibraryView.svelte:230-236`, `RepoToolbar.svelte:62-67`, `StatusStrip.svelte:44-46`, `CommitBox.svelte:55-56`) into pure functions or `$effect.pre` / getters without mutating shared objects during derivation.
- **Replace `$effect` -> `$derived` where pure**:
  - `FileDiffPane.svelte:74-80` (`hunks`, `split` as `$derived`), `FindBar.svelte:68-77` (sync cleanly without full map rebuild), `FileHistoryBlame.svelte:51-53` (`mode` synced cleanly).
- **Stop silent `catch {}` & perpetual loading skeletons**:
  - Surface or log cleanly instead of empty `catch {}`: `Sidebar.svelte:313`, `+page.svelte:213, 295`, `RepoView.svelte:510, 712, 897` (report post-push `lfsUnlock` failures as a warning/error instead of silent `console.error`!), `SettingsModal.svelte:78`, `CachesSection.svelte:50, 55`, `ToolsSection.svelte:46, 49` (don't leave AI CLIs stuck on `"Checking…"`).
  - Clear `aria-busy` skeleton & show error message on initial load failure in `SshSection.svelte:244`, `RemotesSection.svelte:122`, `CachesSection.svelte:67`, `RadarSection.svelte:53`.
  - Handle rejections on click actions: `PushDialog.svelte:203`, `SshSection.svelte:228`, `StatusStrip.svelte:58`, `CloneDialog.svelte:184`, `LibraryView.svelte:423`.
  - Fix `SshSection.svelte:180` `[svelte] assignment_value_stale` reactive warning (currently noisy in `pnpm vitest run` stderr).

#### 8.5 Focus, Modals, Popovers & Workflow UX Fixes
- **Autofocus & focus restoration**:
  - `SettingsModal.svelte:88-96`: focus modal dialog on open so `Escape` works at once; refresh section data when reopened instead of keeping stale state hidden under `class:shut`.
  - `LibrarySidebar.svelte:89-107`: autofocus inline folder create/rename `<input>`; handle `Escape` on the input itself.
  - `PushDialog.svelte:78-82`: `await tick()` before `pushButton?.focus()` once `info` loads.
  - Add basic focus trapping (`Tab`/`Shift+Tab` inside `aria-modal="true"`) and restore `previouslyFocused` element on close in `Dialog`, `CommandPalette`, `QuickSwitch`, `SettingsModal`, `ShortcutSheet`.
- **Keyboard & popover bugs**:
  - `LibraryRow.svelte:52-56, 69-80`: `e.stopPropagation()` on Pin `keydown` (Enter/Space) so pinning doesn't also open the repo tab.
  - `RepoView.svelte:1233-1307`: disable `can.find` while `comparing` (`CompareView`) is open; make `Ctrl+1/2/3` (`paneKey`) switch `shownPane` in `layout === "switch"`; filter `F6` `cyclePanes` to visible panes (`offsetParent !== null` / not `display: none` or `visibility: hidden`); handle `Escape` anywhere inside `FindBar` (not just `<input>`); track child `ContextMenu` open state in `RepoView.dialogOpen` (or handle `Escape` capture) so one `Escape` doesn't close both menu and `detail`/`CompareView`.
  - Add click-outside dismissal to `CommitBox.svelte:187-202`, `StatusLane.svelte:32-36`, `RefPicker.svelte:85-111` (plus `ArrowUp`/`ArrowDown` + `Escape` in `RefPicker`).
  - `CommitBox.svelte:208-209` (compact mode `< 440px` tall): collapse only when focus leaves the entire `.commit` container (`onfocusout` checking `relatedTarget`), not on `textarea` `onblur` mid-button-click!
  - `Graph.svelte:347, 355-369, 423`: add `PageUp`/`PageDown`/`Home`/`End`, guard `Ctrl+C` against `shiftKey || altKey || metaKey`, and fix double-click `renameInput` trigger/focus sync (`423`).
  - `src/lib/keymap.ts:18, 30`: fix `"Space"` (not `"Space / Enter"`) for staging, and `"Op log"` (not `"History"`) for `Ctrl+3`.
  - Wire `onsubmit` on `<Dialog>` for `PullStrategyDialog`, `ResetDialog`, `MergeDialog`, `RebaseDialog`, `CherryPickDialog`, `UpdateDialog` so `Enter` works anywhere inside the dialog; pass `busy` to `MergeDialog` and `RebaseDialog`.
  - `CommandPalette.svelte:100-105, 199-202`: disable Checkout/Merge/Rebase/Delete commands when `busy || conflicted`, exclude current branch from Checkout/Rebase lists.
  - `RepoView.svelte:393-403`: disable `can.pull`/`push`/`stash`/`newBranch` while `planning` (`PlanEditor`) is open.
  - `TabBar.svelte:746-759`: anchor overflow `.menu` cleanly (`right: 0; max-width: calc(100vw - 16px)`) so it never clips off right edge; clear `overflowOpen = false` when `overflowTabs.length === 0`.
  - `CompareView.svelte:468` & `ConflictView.svelte:368`: add narrow-window reflow (remove rigid `800px` min-width clipping).
  - `StatusList.svelte:527-535`: show `.act` buttons on `:hover` / `:focus-within` / selected with `display: none` or collapsed width so filenames aren't permanently truncated by 120px of invisible buttons.
  - Fix `DrawnBlocks` spacer height mismatches: `Sidebar.svelte:588` (`22px`), `CompareView.svelte:336` (`20px`), `FileHistoryBlame.svelte:188` (`19px` + border).

**Verify Commit 8**: `pnpm check`, `pnpm vitest run` (add tests for background-tab `WorkingCopy`/`ProposalView`/`TextMerge`/`Dialog` isolation, `TextMerge` cross-file pick isolation, `PlanEditor` unmount cancel, `Graph` same-name branch+tag key, `UpdateDialog` `appModalOpen`, `ConflictView` issue keys).

---

### Block 9 — Frontend Main-Thread Performance, Graph Stability & Viewers/3D

**Goal**: Remove main-thread frame spikes, canvas/layout thrashing, GPU/blob/worker/media leaks, and fix all viewer-specific bugs (`ImageDiff`, `ModelViewer`, `FontViewer`, `PdfViewer`, `VideoViewer`, `AudioViewer`, `DataViewer`, `CurveViewer`, `SpriteViewer`, `MaterialViewer`).

#### 9.1 Core Frontend Main-Thread Performance
1. **Update `<Graph>` in place without destroying it on `graphVersion` (`RepoView.svelte:1625`, `Graph.svelte`, `rows.svelte.ts`)**:
   - Remove `{#key `${opened.id}:${opened.graphVersion}`}` (key only by `opened.id`, pass `graphVersion` as prop to `RowStore` to invalidate & re-fetch visible window while keeping scroll position, focus, `<canvas>`, `ResizeObserver`, and `lanes`).
   - Coalesce `onscroll` (`Graph.svelte:399`) with `requestAnimationFrame`.
   - Batch `drawGraph` strokes (`src/lib/graph/draw.ts:131-139`) by color & dash pattern instead of `beginPath()`/`setLineDash()`/`stroke()` per edge segment.
   - Flatten the 3-effect cascade (`visible -> lanes -> canvas size -> drawGraph`) in `Graph.svelte:99-143`.
   - Add LRU eviction (e.g., max 50–100 chunks) to `RowStore.#chunks` (`src/lib/graph/rows.svelte.ts:8`).
   - Don't rebuild `FindBar`'s entire `Map<number, "text" | "file">` when stepping `at` (`FindBar.svelte:68-77` + `Graph.svelte:156-187`) — pass `hitMap` and `activeRow` separately so `scrollMarks()` only runs when search hits change.
2. **Fix `LayoutMorph` reflow thrashing & hidden-tab work (`src/lib/layoutMorph.ts:152, 171-205`, `RepoView.svelte:184-187, 340, 1360`)**:
   - Use shared `windowSize` (`$lib/windowSize.svelte.ts`) instead of per-tab `<svelte:window bind:innerWidth/Height>`; skip `morphOnChange` when `!active`.
   - Measure target rects once on layout transition (or via `transform: translate3d(...) scale(...)` / cached final boxes instead of stripping/re-adding `data-morph` for two full reflows on every single `rAF` tick!).
3. **Skip redundant text diff IPC when Visual viewer is active (`FileDiffPane.svelte:95-140`)**:
   - Don't run `worktreeFileDiff`/`commitFileDiff`/`compareFileDiff` when `showVisual` is `true` for text-backed visual formats (`.unity`, `.prefab`, `.mat`, `.anim`, `.json`, `.csv`, `.asset`); only fetch binary metadata when needed for binary visual files (or add a lightweight `file_meta` / skip diff when viewer renders from protocol).
4. **Split `RepoView` extras refresh (`RepoView.svelte:444-484`, `Sidebar.svelte:290-318`)**:
   - Trigger `unityInfo`, `lfsInfo`, `tags`, `branchStacks`, `worktreesList`, `branches`, `stashes` on `graphVersion` / `head` / ref changes rather than every single-file `stage`/`unstage` `revision` bump (index-only status changes only need `unityMetaIssues` / `proposals` / `overlap` if applicable).
5. **Other hot-path fixes**:
   - `WorkingCopy.svelte` + `StatusList.svelte`: compute `lfsMatcher` and `fileOrder(status)` once per status update via `$derived` instead of 3–4× per render/click.
   - `WindowControls.svelte:19`: debounce/rAF-throttle `sync()` on `resize` (and only call `isWindowMaximized()` when window size actually changes).
   - `AppStatsBar.svelte:68-76` & `appStats.svelte.ts:31-45`: pause `repoCaches()` 10s poll while `document.visibilityState === "hidden"`, and add an in-flight guard to `statsFeed.tick()`.
   - `CommitBox.svelte:162`: check `if (!atEdge)` *before* calling `sentMessages()` / `JSON.parse(localStorage...)`.
   - `src/lib/diff/highlight.ts:178-222`: use `/y` sticky regexes with `lastIndex` instead of `line.slice(i)` on every token.
   - `src/lib/drawnBlocks.svelte.ts:25-41`: batch all newly intersecting blocks into a single `SvelteSet` update per `IntersectionObserver` callback.
   - **Startup bundle regression (`three.js` in initial chunk)**: `ClayPicture.svelte` statically imports `src/lib/lfs/clay.ts` (which statically imports `three`), dragging `three.js` into the initial `RepoView` bundle. Dynamically `import("$lib/lfs/clay")` inside `ClayPicture.svelte` (after viewport intersection) and dynamically `import("three")` inside `clay.ts`; also share one `IntersectionObserver` (with `{ root }`) across all `ClayPicture` cards instead of one observer per card.

#### 9.2 3D Pipeline (`src/lib/model/*`, `ModelViewer.svelte`)
1. **`fbxPool.ts:89-90, 135-147`**:
   - Fix `dispatch()` to pick the **least-busy worker** (`min slot.busy < PER_WORKER`) so Workers 1–5 actually share work instead of piling ≤8 jobs onto Worker 0!
   - Guard `postMessage()` throws (fail the job & decrement `slot.busy`); handle simultaneous `onerror` + `onmessageerror` without indexing `-1`; optionally terminate idle workers after a cooldown; bound/throttle `fbx.worker.ts:7,57` `pending[]` writebacks so large scenes don't double RAM.
2. **`stage.ts:12, 111, 119, 124, 209, 220-230, 278-293, 444-488, 594`**:
   - Set `this.complete = !growing` in `setModels` (`line 209`) so standalone models actually get instanced!
   - Guard `compileAsync` error handler with `if (this.compiling === compiling)` (`287-291`).
   - Reset `compiling`, `flight`, `complete`, `trickledIn`, and `this.same` in `clear()` (`220`) and `setModels()`/`dispose()`.
   - Dispose full `WebGLRenderTarget` from `pmrem.fromScene(...)` (not just `.texture`).
   - Filter out invisible objects (`!o.visible`) in `pick()` (`444-468`) and guard `width === 0 || height === 0`.
   - Chunk or yield heavy `ModelStage.refresh()` (`Box3`, `compare`, `reinstance`) / `prefab.ts:431` mesh task launches across frames if >N hundred meshes.
3. **`cache.ts:45-58, 68-77, 156-160, 189-223`**:
   - Mark `Line`, `LineSegments`, and `Points` geometries & materials as `userData.shared = true` (and count/dispose them in `ModelCache`, not `ModelStage.release()`).
   - Subscribe `ModelCache` to `textureEvents` to re-run `scheduleTrim()` after async textures finish decoding/uploading; clear `trimTimer` in `clear()`; mark/dispose evicted in-flight models cleanly when they resolve.
4. **`load.ts:52, 88-113, 175-183` & `materials.ts:25-28` & `bitmapTexture.ts:45` & `inlineBatch.ts:41-61` & `prefab.ts:431-458` & `readScene.ts:40-54` & `FBXLoader.js:345`**:
   - Pass `textureEvents` `onLoad` callback into `TrackedFiles`' `BitmapTextureLoader` (`load.ts:108, 175`) so cached textures wake `ModelStage` and never stay black.
   - Thread `AbortSignal` into `BitmapTextureLoader.load()`, `fetchBytes()`, `inlineBatcher`, and bail early before `textures.idle()` in `prefab.ts:458`.
   - Fix Blob URL leaks with `try / finally`: `load.ts:175-183` (`unpackScene`), `readScene.ts:40-54` (`.finally()`), and track/revoke created blob URLs in `FBXLoader.js:345` after textures load (or on non-material images).
5. **`ModelViewer.svelte:70, 80, 123-142, 366-376`**:
   - Dispose resolved uncached `LoadedModel`s if `token !== seq` or if one side succeeded and the other failed (`132-141`).
   - Fix overlapping `"merged"` mode pills (`366-376`): style `before` as `.ghost` with `ghost:` label and position `after` on its proper side.
   - Reset `filter` and `notesOpen` in `reload()`.
6. **`packFbx.ts:49-56` & `geometryCache.ts:36-45`**:
   - Support `InterleavedBufferAttribute` in `packFbx.ts` (deinterleave or read via `getX/Y/Z/W` / `normalized`, matching `packScene.ts:183-193`).
   - Catch `readPacked(buf)` errors in `fetchGeometry()` and fall back to fetching & parsing the raw model URL.
7. **3D Clay Thumbnails (`clay.ts:1-133`, `clayCache.ts:1-49`)**:
   - Evict rejected or non-whole (`!whole`) entries from `pictures` `Map<string, Promise<string | null>>`, include a revision/OID key alongside `${repoId}|${path}` so updated prefabs don't serve stale thumbnails, revoke old `URL.createObjectURL` Blob URLs on eviction/destroy, and decouple caller `AbortSignal` from cancelling the shared render for other callers.
   - Clamp `Math.max(sphere.radius, ...)` so zero-radius bounding spheres don't produce `0, 0` camera near/far planes.
   - Handle `webglcontextlost` / idle disposal for the persistent `renderer` & `kit`.

#### 9.3 Media & Data Viewers (`ImageDiff`, `Font`, `Pdf`, `Video`, `Audio`, `Data`, `Curve`, `Sprite`, `Material`)
1. **`ImageDiff.svelte:78-106, 177-198, 251-281, 285-303, 489-511` + `heatmapWorker.ts:35-51` + `heatmap.worker.ts:24-44`**:
   - Fix swipe divider alignment: apply `clip-path` & `.swipe-line` inside the exact same image-sized wrapper (or compute clip percentage relative to the rendered `<img>` bounds under zoom/pan!).
   - Reset `zoom` and `pan` when `path` changes; add stale guard on `onError` `fetch(url)`; add `color-interpolation-filters="sRGB"` to channel `<filter>`s.
   - Fix `HeatmapWorker`: close `ImageBitmap`s in `finally` / on abort / when only one bitmap succeeds / in `heatmap.worker.ts` even if `pixels()` throws; recover/recreate worker in `ImageDiff` on worker `onerror`.
2. **`FontViewer.svelte:36, 47-94, 141, 183-184, 200-208`**:
   - Capture `(repoId, path, bust)` before `await fontInfo(...)` and use a module-level monotonic counter for `FontFace` family names (and delete old `FontFace`s from `document.fonts` cleanly); fix `after` LFS error check (`/isn't downloaded/`) and render `<SideError>` for `before` errors.
   - Debounce variable-font axis slider updates and virtualize/window `"All glyphs"` grid (don't render 130,000 CJK glyph spans at once).
3. **`PdfViewer.svelte:65-70, 122-125, 154-175` + `pdfdoc.ts:35-86` + `pdf.ts:19-40`**:
   - Guard `draw().catch(...)` on `token === drawSeq && !destroyed`; bump `drawSeq` & cancel `RenderTask`s in `onDestroy`; await cancelled `task.promise.catch(() => {})` before starting a new `page.render({ canvas })` on the same canvas; debounce `ResizeObserver` `draw()`; check `!signal.aborted` before mutating `read[key]`; clear stale `boxes` while the new page renders.
   - Yield or move `matchPages` LCS / text extraction off blocking a single frame on huge PDFs (and avoid retaining all `TextRun`s unnecessarily).
4. **`VideoViewer.svelte:62-65, 149-216, 294-296` + `AudioViewer.svelte:81-85, 116-130, 193, 251` + `mediaClock.svelte.ts:28-90`**:
   - Call `.load()` after `removeAttribute("src")` on cleanup in both `VideoViewer` and `AudioViewer` to release hardware decoders immediately.
   - Fix `findDifferences()` hanging when `v.currentTime === t`, handle `NaN`/`Infinity` duration, add a Cancel button while scanning, and normalize `diffSpans` against `duration = max(before, after)` so marker bars plot at accurate timestamps.
   - Pass `onfail` in `VideoViewer`, call `this.stop()` in `MediaClock` on play error, clear `playError` on retry/switch in `AudioViewer`, allow playing the tail of the longer clip when the shorter `lead` ends, and prevent `AudioViewer` A/B toggle from resetting `time = 0` unexpectedly.
5. **`src/lib/viewers/compare.ts:10-37`**:
   - Listen to `pointercancel` and `lostpointercapture` in `swipeDrag`, guard `r.width === 0`, and add Left/Right arrow keyboard nudging on `.handle`.
6. **Remaining Viewers**:
   - `DataViewer.svelte:27, 120-140`: handle `null <-> value` cell edits cleanly (don't render deleted `old` value as current without `.mod` styling), reset `shown = PAGE` on `filter` change, and window/virtualize rows instead of rendering 40k–400k `<td>`s at once.
   - `CurveViewer.svelte:40, 80, 143, 156, 192-213`: stop drawing `state === "removed"` tracks twice, include removed tracks' keyframe dots, fix disabled+active `"3D"` pill state when `users = []`, binary-search keyframes in `evaluate()` instead of scanning from 0, and use SVG markers/canvas or decimation for dense 60fps keyframe spans.
   - `SpriteViewer.svelte:44-62, 114-121, 154-158, 236-247`: add `<img>` `onerror` + `meta`/`onfetch` LFS card (pass from `FilePreview.svelte:167`), reset `hover` on file switch, fix `<figcaption>` space in swipe mode and mismatched before/after texture aspect sizing.
   - `MaterialViewer.svelte:151-152`: render `<LfsBinaryCard>` / `<SideError>` instead of plain `<p class="err">` when `views.error` is an undownloaded LFS error.
   - `FilePreview.svelte:117-122`: debounce/cancel `warmScene` on rapid commit clicks.
   - **Virtualize / window remaining large DOM lists**: `RevisionDetail.svelte:169`, `UnityMergeTable.svelte:57, 79, 464-480` (also stop running 4 `O(N)` passes over all rows on every single pick!), `TextMerge.svelte:239-291`, `LfsDownloadsDialog.svelte:275-305` (also memoize `454` inline filter), `RefPicker.svelte:29-47`, `FileHistoryBlame.svelte:138-149`.

**Verify Commit 9**: `pnpm check`, `pnpm vitest run`, `pnpm build` (add tests for `fbxPool` multi-worker distribution, `ModelCache` `Line`/`Points` + async texture trim, `FontViewer` stale switch, `PdfViewer` stale error, `DataViewer` deleted cell, `CurveViewer` removed track, `ImageDiff` swipe math).

---

### Block 10 — Stylesheet Simplification, Z-Index & Contrast/Focus Fixes

**Goal**: Cut net CSS by ~2,000+ lines (~20–25% gross CSS reduction from 9,810 lines across `app.css` + 101 `.svelte` `<style>` blocks, where `LfsDownloadsDialog.svelte` is now #1 largest at 464 lines) with zero visual regressions in light or dark mode, while fixing every layering, contrast, focus-ring, invalid-CSS, and overflow bug.

1. **Consolidate Tokens & Dark Mode (`src/app.css`)**:
   - Deduplicate `:root` dark palette and `button.pri` dark rules (~101 lines -> resolve `"system"` theme in `prefs.svelte.ts`'s `applyTheme()` via `matchMedia("(prefers-color-scheme: dark)")` or `light-dark()`).
   - Declare `interpolate-size: allow-keywords; --fold: 0.26s cubic-bezier(0.2, 0.7, 0.2, 1); --fold-back: cubic-bezier(0.8, 0, 0.8, 0.3);` once on `:root` and reset `--fold: 0s` once inside `@media (prefers-reduced-motion: reduce)` (removing 6 duplicate `interpolate-size` rules, 4 local `--fold` definitions, and 6 redundant reduced-motion blocks).
   - Add contrast ink tokens `--on-l0` (`#fff` light / `#0b1622` dark) and `--on-l1` (`#fff` light / `#10141b` dark); add `--scrim`, `--scrim-soft`, `--shadow-xs`, `--shadow-pop`, `--shadow-modal`, `--shadow-drawer`.
2. **Fix Unified `--z-*` Layering Scale**:
   - `--z-sticky: 1`, `--z-local-pop: 5`, `--z-drawer: 20`, `--z-strip: 25`, `--z-toast: 30`, `--z-modal: 40`, `--z-expanded: 50`, `--z-update: 60`, `--z-menu: 70`.
   - Update `Dialog.svelte:8,51` default `layer` from `20` -> `40` (fix all 14 normal `<Dialog>`s rendering under `StatusStrip` `30`, `OverlapHeadsUp` `30`, `TabBar` `.menu` `25`, and drawer `40`).
   - Update `ContextMenu.svelte:99` `z-index` from `30` -> `70` (fixes Copy menu & right-click menus opening behind modals `40–60`, drawers, and expanded viewers `50`).
   - Move `RepoView.svelte:1857,1879` & `LibraryView.svelte:628,643` drawers to `--z-drawer` (`20`) / `19`, and `StatusStrip` to `--z-strip` (`25`, or higher only when floating without blocking modals). Also replace `68056a2`'s `z-index: 19` workaround in `LfsHeadsUp.svelte` & `OverlapHeadsUp.svelte` with `--z-local-pop` / `--z-drawer` cleanly paired with `Dialog`'s `--z-modal` (`40`), and close `sideOpen` when opening any dialog from `Sidebar` (`RepoView.svelte:1471-1484`).
3. **Fix Contrast, Invalid CSS, Missing `.sm` & Focus-Visible Bugs**:
   - **Restore `:focus-visible` on all 26 `all: unset` controls**: replace `all: unset` on interactive buttons/links/handles in 26 sites (`CompareView`, `ImageDiff`, `GraphOrderToggle`, `FindBar`, `RepoView`, `Sidebar`, `StatusList`, `OpLogPanel`, `PlanEditor`, `SuggestInput`, `TextMerge`, `WorkingFileDiff`, `ModelViewer`, `PdfViewer`, `SpriteViewer`, `VideoViewer`, `AppStatsBar`, `LibraryView`, `RepoToolbar`, `StatusStrip`, `SshSection`) with `app.css`'s `.bare` / clean reset that preserves `:focus-visible`.
   - **Fix 6 theme contrast bugs**:
     1. `ModelViewer.svelte:819-821` `.transport select option`: remove `color: #111;` (or set `background: var(--panel); color: var(--fg);`).
     2. `CompareView.svelte:544-558` & `RefPicker.svelte:138-153` `.ab.a`/`.ab.b`: use `color: var(--on-l0)` / `var(--on-l1)` instead of `#10141b`.
     3. `AudioViewer.svelte:352-360` & `VideoViewer.svelte:473-481` `.play`: use `color: var(--on-l0)` instead of `#fff`.
     4. `ModelViewer.svelte:600-603` `.lbl.ghost`: use `color: var(--on-l1)` instead of `#fff`.
     5. `ModelViewer.svelte:778-786` `.notes select`: use `background: var(--panel); color: var(--fg); border: 1px solid var(--line);` instead of `rgb(255 255 255 / 0.35)`.
     6. `SpriteViewer.svelte:313-328` & `VideoViewer.svelte:430-446` `.handle`: add `box-shadow: var(--shadow-xs)` / border so swipe handle never disappears over white content.
     7. `LfsDownloadsDialog.svelte:504-507, 716, 743` & `LfsHeadsUp.svelte:62`: replace hardcoded hex dark/border colors (`#56b4e9` etc.) and undefined `var(--accent)` with semantic theme tokens (`--l0`, `--bg`, `--panel`, `--fg`).
   - **Fix invalid CSS**: `FontViewer.svelte:282` `.sample-input input { font: 12px inherit; }` -> `font-size: 12px; font-family: inherit;`.
   - **Fix broken `.sm` buttons**: define global `.sm` (`CompareView.svelte:204,234,248,356`, `OverlapHeadsUp.svelte:48`, `LfsHeadsUp.svelte:36,44` + other callers).
   - **Fix `LibraryView` search & overflow**: add `:focus-within { border-color: var(--l0); background: var(--panel); }` and `min-width: 0` on `.search` & `.search input` (`LibraryView.svelte:495-518`). Fix bare `1fr` -> `minmax(0, 1fr)` in `SettingsModal:340,369,395`, `IdentitySection:117`, `AppStatsBar:325`, `FontViewer:289`, `UnityMergeTable:792`, `CommitDetail:126`, `VideoViewer:454`.
   - **Fix `FindBar.svelte:274`**: stop `.scan` pulse animation under `@media (prefers-reduced-motion: reduce)`.
   - **Remove intra-file duplicates**: `LibraryView.svelte:548-553` & `557/657`, `RepoToolbar.svelte:168/233`, `TabBar.svelte:646/653`; remove dead `.thin` / `.locklist` / unstyled orphans where truly unused (preserve all e2e hook classes!).
   - **Unify cursor & `backdrop-filter`**: standardize `cursor: default` across desktop controls; evaluate replacing `ModelViewer.svelte:652` `backdrop-filter: blur(6px)` with opaque/translucent panel token to avoid WebGL readback per frame.
4. **Extract Shared Primitives into `src/app.css` (or `src/styles/{tokens,primitives,overlays,viewers}.css`)**:
   - **Utilities**: `.sp`/`.grow`, `.trunc`, `.muted`, `.mono`, `.ok`, `.bad`, `.d-add`/`.d-del`/`.d-mod`.
   - **Buttons & controls**: `.sm`/`.xs`, `.btn-x`/`.close`, `.link`, `.seg` + `.tbtn` (+ `.seg-dark`), `.segb`, `.play`, `.fetchbtn`.
   - **Pills/tags/chips**: `.pill` (`.ok`, `.ptr`, `.warn`), `.tag` (`.lfs`), `.chip` (`.on`, `.yours`, `.theirs`, `.clash`, `.edited`), `.dot`.
   - **Banners & heads-ups**: shared `.banner` (collapses `MergeBanner.svelte`, `RebaseBanner.svelte`, `SequencerBanner.svelte` `<style>` blocks to **0 lines**) and shared `.headsup` (deduplicates `LfsHeadsUp.svelte` + `OverlapHeadsUp.svelte`).
   - **Section headings, forms & states**: `.sh`, `.state`, `.err-msg`, `.err-box`, `.field`, `.chk`, `.opt` (`.sel`), `.sec-h`, `.idform`, `.search-box`, dialog `p { margin: 0 }`, `.list-row`, merge `SettingsModal` `.kit :global(...)` rules, and extract shared shelf/tree/chip styles out of `LfsDownloadsDialog.svelte` (464 CSS lines).
   - **Overlays, drawers & viewers**: `.overlay` (`.top`/`.center`), `.modal-card`, `.popover`, `.drawer-scrim` + `.drawer-side`, `.v-cap`, `.v-chrome` (light/dark), `.v-gate`, `.v-stage` (`.side`/`.swipe`/`.onion`), `.swipe-line`, `.swipe-handle`, ultrawide `.insp-wide` (`ProposalView`, `RevisionDetail`), and replace `LibraryView` brittle `:nth-child(3|4|n+7)` column selectors with explicit column classes (`.col-loc`, `.col-meta`, `.col-branch`, etc.).

**Verify Commit 10**: `pnpm check`, `pnpm vitest run`, `pnpm build` (visually/DOM-check all e2e selectors remain intact).

---

### Block 11 — Codebase Decomposition, Dead-Code Cleanup & `CLAUDE.md` Sync

**Goal**: Shrink oversized files cleanly, remove dead exports/functions, deduplicate remaining cross-component helpers, update `CLAUDE.md`, and pass the entire end-to-end verification suite.

1. **Decompose `RepoView.svelte` (2,151 lines -> <700 lines) & `LfsDownloadsDialog.svelte` (967 lines -> <450 lines)**:
   - Extract `src/lib/repo/extras.svelte.ts` (`RepoExtras`) to own `unityState`, `metaIssues`, `lfs`, `locks`, `tagList`, `stackList`, `proposalList`, `worktreeList`, `branchData`, `opStats`, `reflogEntries`, `staleOriginIds`, `refreshLocks()`.
   - Extract `HistoryHeader.svelte` (FindBar + header fold measurements `centerW`/`phW`/`headW`/`findW`/`findEasing`/`findBack`), and split `LfsDownloadsDialog.svelte`'s shelf/tree/clay sub-views into small components.
   - Use Svelte `setContext` for repo actions (`stage`, `unstage`, `discard`, `checkout`, `merge`, `rebase`, `stashWrite`, `openDialog`) and unify `getPaletteContext()`, `menuItems()`, `commitActions()` instead of drilling 30–40 props.
2. **Split `src/lib/api.ts` (2,078 lines) & remove dead code**:
   - Split into domain modules (`src/lib/api/{client,repo,merge,library,viewers,settings}.ts`) re-exported from `src/lib/api.ts` so existing imports keep working while shrinking per-file complexity.
   - Remove dead exports (`cancelFetch`, `prUrlWithBase`, `onFetchProgress` if unused), collapse identical `BinarySide` / `SideInfo` types, remove redundant `toolDiagnostics()` call in `SettingsModal.svelte:71` (reuse `gitInventory()` / `gitInfo`), and inline unused internal interfaces.
3. **Deduplicate remaining frontend helpers & components**:
   - Share base modal wrapper across `SettingsModal`, `CommandPalette`, `QuickSwitch`, `ShortcutSheet` (with focus trap & restore).
   - Unify `formatBytes` (`$lib/text.ts:4`) and `formatSize` (`$lib/merge/resolve.ts:112`).
   - Use `$lib/time.ts:46` `clock()` everywhere (`OpLogPanel:64-67`, `PlanDone:38`, `UnityMergeTable:178`).
   - Extract `ArmedConfirm` rune helper for 3-second two-click confirms (`Sidebar.svelte:324-369`, `StatusList.svelte:194-209`).
   - Replace hand-rolled `SideFetches` in `SidePick.svelte:95-174` with `$lib/lfsFetch.svelte.ts`.
   - Import `FOLD_MS` and `reducedMotion` from `$lib/motion` in `TabBar.svelte:159-160`.
   - Extract shared `toggleSet` helper (`Sidebar`, `LibrarySidebar`, `PushDialog`, `ProposalView`, `LfsDownloadsDialog`, `CompareView`).
   - Remove dead `cloneInitialFolder` in `src/routes/+page.svelte:79, 448, 528`.
   - Consolidate `<SwipeDivider>` across 5 viewers (`ModelViewer`, `VideoViewer`, `PdfViewer`, `SpriteViewer`, `ImageDiff`), `<ViewerError>` across 7 viewers, `ViewerFrame` around `ModelViewer`, and `VersionPair` across `FontViewer`/`CurveViewer`/`MaterialViewer`/`SpriteViewer`/`DataViewer`.
4. **Rust dead-code & duplication cleanup**:
   - Remove `oplog::label_paths` (`oplog.rs:709`), `config::ConfigScope` (`config.rs:31`), `unity.rs:415` `p_ours`.
   - Replace `stash::stash_file_change` (`stash.rs:390-421`) with `diff::file_change`.
   - Deduplicate `worktree.rs:214-231` vs `:252-269` (`apply_hunk_to`/`apply_lines_to`), `cli.rs:72-199` stdin runner, `session.rs:205-220` vs `:1896-1904` open-repo lookup, `branches.rs`/`remote.rs`/`ops.rs` rev-walk helper, and `remote.rs:385` vs `config.rs:95` config helper.
   - Redact potential embedded credentials in `cli.rs:253` `command_error`.
5. **Sync `CLAUDE.md`**, remove `docs/review-handoff.md` (`git rm docs/review-handoff.md`), and run full verification.

**Final Verification (Commit 11)**:
```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm check
pnpm vitest run
pnpm build
pnpm e2e   # if approved by Max
git status -s
```

---

## 4. Verification & Commit Protocol (PowerShell 5.1)

Run after every Rust-touching block:
```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { throw "clippy failed" }
cargo test --workspace; if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
```

Run after every frontend-touching block:
```powershell
pnpm check; if ($LASTEXITCODE -ne 0) { throw "svelte-check failed" }
pnpm vitest run; if ($LASTEXITCODE -ne 0) { throw "vitest failed" }
```

Commit per block (always excluding `docs/review-handoff.md` in Blocks 1–10, then `git rm docs/review-handoff.md` in Block 11):
```powershell
git status -s
git add -A -- . ":!docs/review-handoff.md"
git commit -m "<concise one-line summary>"
```

---

## 5. Starter Prompt for Next Session

> Read `docs/review-handoff.md` in full, confirm the 3 open decisions with me briefly if needed, then execute Commits 1 through 11 sequentially — verifying and committing each block cleanly on `main` (leaving `docs/review-handoff.md` untouched in Commits 1–10 and removing it with `git rm docs/review-handoff.md` in Commit 11 once Commit 11 passes all checks).
