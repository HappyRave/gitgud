# 07 — Build, Release & Testing

## Cargo Workspace & Dependencies

Root `Cargo.toml` uses **Cargo resolver 3**, **`[workspace.package]`** (`version = "0.9.1"`, `edition = "2024"`, `publish = false`), and **`[workspace.dependencies]`** inherited by all 6 crates (`gitgud-git`, `gitgud-media`, `gitgud-unity`, `gitgud-core`, `gitgud-cli`, `src-tauri`).

- **Profiles:** `[profile.dev.package."*"]` builds dependencies at `opt-level = 2` with line tables so `gix`, YAML, and image decoders stay fast in debug builds while workspace crates rebuild quickly. Release builds use `codegen-units = 1`, `lto = true`, `opt-level = 3`, `strip = true`.
- **`src-tauri`:** `crate-type = ["rlib"]` only (no unused mobile `staticlib`/`cdylib` targets on Windows). `specta-typescript` lives in `[dev-dependencies]` (used solely by `#[cfg(test)] mod bindings`).
- **`gitgud-media`:** `symphonia` enables only the codecs/formats routed in `audio.rs` rather than `features = ["all"]`.
- **Intentional trade-off — `specta` in `gitgud-git`:** `specta` remains an unconditional dependency of `gitgud-git` because 44 files derive `specta::Type` directly. Feature-gating all 44 files for `gitgud-cli` alone would add heavy `cfg_attr` noise for marginal compile-time gain.
- **Intentional trade-off — two HTTP clients:** `hosting.rs` uses the blocking `ureq`; `reqwest` is only there because `tauri-plugin-updater` needs it. Moving `hosting.rs` to `reqwest` would bring an async runtime into `gitgud-core`, which has none.

## IPC Bindings Generation

`src-tauri/src/bindings.rs` runs as a regular Rust unit test (`bindings_are_up_to_date`):

- Exports TypeScript definitions via `tauri-specta` with `FiniteFloats` normalization and collapses phased `_Serialize`/`_Deserialize` pairs. A type no command names (registered with `typ`) also goes in `EXTRA_PHASED_ROOTS`; the test fails when one is missing or gone.
- `ident_tokens` and `rewrite_idents` skip both comments and quoted string literals (`"..."`, `'...'` with `\` escapes).
- Regenerate after changing any `#[derive(specta::Type)]` type or Tauri command signature:

```powershell
$env:UPDATE_BINDINGS = "1"
cargo test -p gitgud bindings_are_up_to_date --quiet
Remove-Item Env:UPDATE_BINDINGS
```

## Release & Dev Channels (`scripts/release/`)

- **Version files (`VERSION_FILES`):** `package.json`, `src-tauri/tauri.conf.json`, and root `Cargo.toml` (`[workspace.package]`) — bumped together by `scripts/release/release.ts`, which then runs `cargo update --workspace --quiet`.
- **Shared preflight (`sh.ts::runChecks`):** Both `devBuild.ts` (`--local`) and `release.ts` run the same check pipeline: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `pnpm check`, `pnpm vitest run`, `pnpm coverage`, `pnpm --dir site check`, and `pnpm --dir site test` (plus `pnpm e2e` when `--e2e` is passed).
- **Rollback safety:** `devBuild.ts` keeps its `undo` handler armed across `git push` and runs `git reset --quiet HEAD~1` + restores `docs/changelog/dev/next.md` if push fails.
- **Portable packaging (`scripts/package-portable.ps1`):** Pins `pnpm@12` fallback to match CI workflows and `package.json`.
- **Website (`site/`):** Static SvelteKit site built from `main` with `docs/changelog/dev` fetched from `dev`. `pages.yml` watches `site/**`, `docs/changelog/**`, `scripts/release/{changelog,changelogFiles,markdown,semver}.ts`, and `.github/workflows/pages.yml`.

## Test Pyramid

| Layer | Runner | Scope | Key Command |
|---|---|---|---|
| Rust unit & proptest | `cargo test` | Pure algorithms (`topology`, `unity_merge`, `yaml_load`, `paths`, `hosting`, `protocol`, `font`, `audio`, etc.) | `cargo test --workspace` |
| Rust integration | `cargo test` (`gitgud-core/tests/`, `gitgud-cli/tests/`) | 42 suites running real `git` / `git-lfs` via `testing::TestRepo` (`test-util`, isolated `testing.gitconfig`, `like_git` oracle, `interrupted` crash recovery) | `cargo test -p gitgud-core --test oplog` |
| Tauri IPC | `tauri::test` (`src-tauri/src/tests/`) | Real command dispatch, protocol origin/range handling, `bindings_are_up_to_date` | `cargo test -p gitgud` |
| Frontend unit | Vitest + jsdom (`src/**/*.test.ts`, 213 files) | Shuffled order, strict `mockCommands` rejecting unmocked IPC, coverage floor in `vite.config.ts` | `pnpm coverage` |
| Release scripts | Root Vitest (`scripts/**/*.test.ts`) | Version bumping, changelog parsing, markdown safety | `pnpm vitest run scripts` |
| Website | Vitest (`site/src/**/*.test.ts`) | GitHub releases and their pages, changelog notes | `pnpm --dir site test` |
| E2E (Windows) | Node test runner + Playwright over WebView2 CDP (`e2e/*.test.ts`, 30 files) | Real `gitgud.exe` with isolated `GITGUD_LIBRARY`, installer hook test (`makensis` required on CI), git commands and backend calls counted per main action, screenshot capture on failure | `pnpm e2e` |

> **Windows note:** When running `cargo test --workspace` from PowerShell, ensure `C:\Program Files\Git\usr\bin` is on `PATH` so `gix` can execute `cat` for the clean-filter tests in `crates/gitgud-core/tests/oplog.rs`.

## CI Workflows (`.github/workflows/`)

- `ci.yml` — On pushes to `main` and `dev`, and PRs to `main`. The `checks` status `main` requires covers Rust `fmt` and `clippy -D warnings`, `nextest`, the frontend (`svelte-check`, Vitest with coverage) and the site. PRs also get an unsigned `pr-build`, which `checks` doesn't wait for.
- `e2e.yml` — Nightly on `dev` (01:23 UTC): Playwright E2E + `cargo llvm-cov nextest --workspace --fail-under-lines 85`; triggers `dev-build` when on `dev`.
- `dev.yml` — Dispatched dev build (`X.Y.Z-dev.N` via `GITGUD_VERSION`), updates `channel-dev` prerelease.
- `release.yml` — On every push to `main`: when the version there isn't released yet, runs `ci.yml`, builds, creates the `v*` tag and publishes the `Latest` release with `latest.json`.
- `pages.yml` — Builds and deploys `site/` to GitHub Pages.
