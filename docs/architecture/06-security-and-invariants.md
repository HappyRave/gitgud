# 06 — Security & Invariants

gitgud operates on untrusted repositories (cloned code, attacker-controlled filenames, symlinks, YAML/images/fonts/archives, remote API responses, and coding-agent tool calls). This chapter summarizes the active defense layers.

## Trust Boundaries

```mermaid
flowchart LR
    Repo["Untrusted Repo Contents<br/>(paths, symlinks, YAML, images, fonts, CSV)"] --> Parsers["Bounded Rust Parsers<br/>(yaml_load, image_limits, brotli, symphonia)"]
    Repo --> Paths["paths.rs<br/>(work_tree_path, leads_outside, is_git_dir)"]
    WebView["WebView2 (CSP enforced)"] -- "Origin-checked" --> Proto["gitgud:// Protocol<br/>(nosniff, CSP: sandbox, Range 416)"]
    GitOut["git / git-lfs / Remote APIs"] --> Redact["redact_credentials + validate_pagination_url"]
    Agent["Coding Agent (CLI / MCP)"] --> CLI["gitgud-cli<br/>(read / propose / lock only)"]
```

## Key Defenses

| Surface | Protection | Where |
|---|---|---|
| **Path & symlink traversal** | Rejects absolute paths, `..`, NUL, `.git` aliases (`.git.`, `.git `, `GIT~1`), and dangling symlinks resolved lexically up to 16 hops | `crates/gitgud-git/src/paths.rs`, `worktree.rs`, `oplog/restore.rs` |
| **External app launches** | Blocks executable/script extensions (`BLOCKED_OPEN_EXTS`) after trimming Windows trailing `.` and spaces; verifies `Session::knows_root` / `LibraryStore::knows_root` before `launch_in_repo` | `crates/gitgud-media/src/open_copies.rs`, `crates/gitgud-core/src/launch.rs` |
| **WebView & `gitgud://` protocol** | Explicit CSP in `src-tauri/tauri.conf.json`; `allowed_origin` allowlist with `Vary: Origin`; `X-Content-Type-Options: nosniff`; `Content-Security-Policy: sandbox`; HTTP `416` on empty/truncated ranges; `503` on saturated pool | `src-tauri/src/protocol.rs`, `src-tauri/tauri.conf.json` |
| **Git CLI argument injection** | All paths go through `--pathspec-from-file=-` (NUL-terminated) with `--literal-pathspecs`; refs/options guarded with `--end-of-options` and `--`; `GIT_CEILING_DIRECTORIES` / `no_repo_dir()` prevents accidental discovery outside target | `crates/gitgud-git/src/cli.rs`, `lfs.rs`, `history.rs`, `oplog/branch_config.rs` |
| **Credentials & SSH** | `GCM_INTERACTIVE=never`, `GIT_ASKPASS=""` on background runs; credential redaction on logged stderr; SSH key dir/file permissions (`0o700`/`0o600`) and `validate_host` | `crates/gitgud-git/src/cli.rs`, `crates/gitgud-core/src/ssh.rs` |
| **Untrusted data parsing** | Streaming `yaml_load` (depth limit, no aliases); `DiffBlob` header size checks before blob loads; TGA/PSD dimension bounds + `image_limits()`; WOFF2/Brotli validation; safe Markdown renderer in release scripts | `crates/gitgud-unity/src/yaml_load.rs`, `gitgud-media/src/{image/decode,font}.rs`, `scripts/release/markdown.ts` |
| **Remote hosting APIs** | `validate_pagination_url` checks every `next` link against the API origin before following pagination (including Bitbucket workspaces) | `crates/gitgud-core/src/hosting.rs` |
| **Installer & updater** | Refuses in-place updates on portable builds; waits for active writes and checks `ensure_no_work()` before `update.install()`; NSIS aborts loudly if renaming running `gitgud-cli.exe` fails | `src-tauri/src/updater.rs`, `src-tauri/windows/hooks.nsh` |
| **CI & supply chain** | Actions pinned to full commit SHAs across `ci.yml`, `dev.yml`, `e2e.yml`, `release.yml` (and shared actions in `pages.yml`); unsigned `pr-build`; `e2e.yml` `dev-build` guarded to `dev` ref only; workflow inputs passed via `env:` | `.github/workflows/*.yml` |

## Agent Safety Invariants

- `gitgud-cli` enforces a strict capability boundary at compile time by linking only `gitgud-git`.
- MCP validates lock paths, handles protocol negotiation (`2024-11-05` / `2025-03-26` / `2025-06-18`), drops notifications and cancelled replies, and on EOF gives reads 2 s to end but always lets a proposal or lock under way finish.
- Agent proposals live in isolated `refs/gitgud/proposals/<id>` commits created via a temp `GIT_INDEX_FILE`; they never touch `HEAD`, the user's index, or the working tree until explicitly approved in the app.
