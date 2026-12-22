# Handoff: partial LFS (R10 → R17 / R18)

Written 2026-12-05, through `8a37f2c`, for the next session picking up partial LFS.

## Read first

1. `CLAUDE.md`: the **Partial LFS** paragraph (architecture, parts, packs, levels, follow), then the
   global rules it loads. Max's rules that matter most here:
   - Plan first, then go.
   - Ask before any design fork.
   - Edit files with Edit / Write, never from the shell (a hook refuses `sed -i`, heredocs into
     files, etc.).
   - Don't commit unless asked.
   - Leave no trace: stop preview servers and reset the browser viewport.
2. `docs/lab/decisions.md`: R17 and R18. Each verdict is quoted with its date, followed by what was
   applied.
3. `docs/lab/skipped.html` (R17) and `docs/lab/downloads.html` (R18): the rounds as Max saw them,
   with screens, workflows and the questions.

## What it is

A Unity repo can keep only the LFS files its scenes use, and leave everything else as pointers. The
state is saved in `.git/gitgud/lfs-partial.json`. The include list lives in
`.git/gitgud/lfs-include.config`, which `.git/config` includes, so plain git-lfs follows the same
choice.

R17 and R18 (both 2026-12-05) made this something you can live with day to day.

**R17 · Living with a partial repo**

- **V2, shapes always.** Every model file comes down, even in skipped packs, so every prop keeps its
  shape in Unity.
- **The follow rules:**
  - B1: after any HEAD move, download what the followed scenes now reach. It only ever adds files.
  - B2: an edited or unpushed scene or prefab is followed automatically.
  - B3: an edited or unpushed LFS file is kept.
  - B4: a scene Unity has open that you don't follow gets one offer.
  - B5: only Free turns files back into pointers, and it's refused while Unity is open.
  - B6: automatic downloads ask first above 500 MiB (`ASK_ABOVE`).

**R18 · D2 pack shelf.** The downloads dialog shows:

- a donut and legend for the whole repo;
- scene chips with on/off switches, plus offers for scenes Unity has open;
- filter pills and a search box (a pack, prop or file name);
- a card per pack: three clay pictures, a gauge in the five part colours, one line on why the pack
  is here, and a Lean / Auto / All control;
- an opened card's file tree;
- a gathered "Free…" button in the footer.

## Where the code is

| Piece | Files |
|---|---|
| Plan, parts, packs, levels, `update` (add-only), `apply` (Free), `adopt`, `follow_key` | `crates/gitgud-unity/src/partial_lfs/` |
| Pull follows with `ASK_ABOVE` and returns `PullResult.lfs`; `lfs_partial_update`; `lfs_follow_check` (cached per repo by `follow_key`) | `crates/gitgud-core/src/session/lfs.rs`, `keeper.rs` |
| Integration tests (18 + the ignored corpus test) | `crates/gitgud-core/tests/partial_lfs.rs` |
| Tauri commands `lfs_partial_plan` / `_apply` / `_update`, `lfs_follow_check` | `src-tauri/src/lib.rs` |
| Types and wrappers (`LfsPlan`, `Pack`, `Followed`, `FollowCheck`, `LFS_ASK_ABOVE`) | `src/lib/api.ts` |
| Dialog logic (levels, gauges, why line, shelf filter, tree, scene chips) | `src/lib/lfs/partial.ts` (+ test) |
| Tab follow: check after each settled status read and on the 2-min tick, auto download under the limit, heads-up otherwise | `src/lib/lfs/follow.svelte.ts` (+ test), `LfsHeadsUp.svelte`, wired in `RepoView.svelte` |
| Dialog | `src/lib/components/lfs/LfsDownloadsDialog.svelte` (+ test) |
| Clay pictures | `src/lib/lfs/clay.ts`, `ClayPicture.svelte` |
| Browser mock (file-level mission-z-2: packs, scenes, follow) | `src/lib/dev/mockData.ts` (`MOCK_PACKS`, `mockLfsPlan`) |

## Where it stands

- **Checks.** Everything passed at `e625945`: `cargo fmt`, clippy, the full core suite, the 64 IPC
  tests, `svelte-check` and the full vitest suite. `8a37f2c` (the scene-offer fix) only reran the
  LFS vitest files and `svelte-check`.
- **Real app.** The debug build was checked on mission-z-2 (`D:\VEX\Games\mission-z-2`, a whole
  repo, Unity closed). The dialog plans in about 3 s and the clay pictures draw.
- **Mock only.** The follow notice and its Follow / Download buttons were checked in the mock
  (`/?mock`). They have not been seen in the real app.
- **The corpus is still whole.** Nobody has made it partial yet.

## Next tasks

### 1 · See a scene opened in Unity right away (done 2026-12-05)

Landed as `scene_watch::UnityScenesWatcher` + the `unity-scenes` event, as planned below. A
`Library/` created later is watched too (Max, 2026-12-05: "Yes, watch for it"). Not yet seen in the
real app with Unity.

Before: an open scene was only noticed by the 2-min check. Unity rewrites only
`Library/LastSceneManagerSetup.txt`, and the watcher ignores `Library/`.

- **Watcher** (`watch.rs`). If the repo has a Unity project (`unity::find_unity_root`), also
  watch `<project>/Library` without subfolders. Route only events whose file name is
  `LastSceneManagerSetup.txt`, debounced the same 150 ms. They go to a second callback, not to the
  repo refresh.
- **Tauri.** That callback emits a new `unity-scenes` event with the repo id. Add it to the event
  helpers in `api.ts` and to `mockCommands`' event support if tests need it.
- **RepoView.** On the event, call `checkLfsFollow(id)`. The backend replans on its own, since that
  file's mtime is part of `follow_key`.
- **No `Library/` yet** (a fresh clone): don't watch it. The 2-min check still covers that case.
  Watching the project root for `Library/` being created is optional; ask Max first.
- **Cost.** Unity writes top-level `Library/` files often; each event costs one name comparison.
- **Tests:**
  - core watcher test: writing the file fires the new callback and not `on_change`; another
    `Library/` file fires nothing;
  - vitest: the event leads to `lfs_follow_check`.

### 2 · Clay pictures must never download (done 2026-12-05; Max picked A)

Landed as planned below. Meshes that couldn't load are removed from the picture (they'd draw as
wire boxes). `Repo::model_info_unfetched` uses kept results but never keeps its own.

Model reads go through `Repo::lfs_resolve_with_fetch(git, …, AUTO_FETCH_MAX_BYTES)`, which
downloads LFS objects under 25 MiB. A clay picture of a prefab whose mesh is in a Lean pack (or one
nested prefab away) would download it.

The dialog already skips Lean packs and prefabs still in the cloud
(`drawable` in `LfsDownloadsDialog.svelte`). That is a shortcut, not a guarantee.

**A (pick): a "don't fetch" switch.**

- `Session::model_bytes`, `inline_meshes` (and `inline_mesh`), `terrain_glb` and `model_info` take
  `fetch: bool`. With `false`, call the readers with `git = None` (or max 0), so a missing object
  fails with "isn't downloaded".
- `Files::with_git` is what lets `model_info`'s prefab walk fetch: skip it when `fetch` is false.
  Check `model/tree.rs:73`, `model/mod.rs` (`lfs_resolve_with_fetch` at ~184 / ~278, `with_git` at
  ~361 / 510 / 544 / 631).
- `/model` reads `fetch=0`. The `model_info` command gets `fetch?: boolean`, default true, so the
  viewers are unchanged.
- `clay.ts` passes `false` everywhere: `modelInfo(…, fetch false)`, and `&fetch=0` on `modelUrl` /
  `meshesUrl` / `terrainUrl`.
- A mesh that isn't on disk is then simply missing from the picture. A prefab left with no meshes
  returns null and keeps the placeholder.
- **Tests:**
  - core: reading with fetch off, from a pointer whose object exists on the bare remote, fails and
    leaves nothing in `.git/lfs/objects`; with fetch on it still fetches;
  - IPC: `model_info` with `fetch: false`;
  - protocol: `images.rs` with `/model?…&fetch=0`.

**B (not picked): choose drawable prefabs in the plan.** `Pack.prefabs` would only list prefabs
whose GUID reach is all on disk. That gives better picture choice, but it's a choice, not a
guarantee, and it costs one walk per prefab. It could come later on top of A.

### 3 · A real trial on a partial repo (Max drives it in daily work, 2026-12-05)

Make mission-z-2 partial ("Keep only what I use · free 12 GB", Unity closed). Then pull, check out a
branch, edit a scene in Unity, open an unfollowed scene, and raise a pack to All. Watch:

- the strip lines;
- the heads-up;
- Unity's reimport on focus;
- the ~3 s replans;
- that nothing turns into a pointer except on Free.

Ask Max before doing any of it.

### 4 · A real-app test for follow (done 2026-12-05: `e2e/lfs-follow.test.ts`)

The limit comes from the backend (`FollowCheck.askAbove`); debug builds read
`GITGUD_LFS_ASK_ABOVE` (Max picked the test-only override).

Add an `e2e/` spec on a `TestRepo` with LFS (the core fixture in `tests/partial_lfs.rs` shows how).
Make the repo partial, push a commit with a new scene reference from a second clone, then pull: the
strip says "Downloaded …". Then raise the download above the limit (a lower limit isn't
configurable; use a big file or add a test-only env override, and ask Max first): the heads-up
shows. `GITGUD_OPEN` opens the repo; files run one at a time.

### 5 · Check pictures load as the shelf scrolls (done 2026-12-05)

On mission-z-2 (291 slots), scrolling `.shelf` a screen every 6 s: 15 pictures at the top, 72 by the
bottom (the rest have no prefab to draw, or one with no mesh). The run found the disk cache never
stored anything: a POST typed `image/png` drew a CORS preflight the protocol refuses; it now sends
bare bytes. After that: first run 72 kept, next run 72 read back. A prefab with no mesh to draw is
kept as an empty picture (2026-12-05): on mission-z-2 43 of 44 come back empty; the last has a mesh
that fails to load, so it isn't kept and is tried again each session.

`ClayPicture` uses an `IntersectionObserver` per card. On mission-z-2 the first 15 pictures drew,
but the scripted wheel scroll likely missed the shelf, so the count didn't change. Scroll the
`.shelf` element itself and confirm more pictures arrive.

### 6 · Keep the pictures between sessions (done 2026-12-05; Max: "Yes, cache to disk")

`$lib/lfs/clayCache.ts`: stored through `/geometry` under a SHA-256 of the assembled scene and its
model files' keys; a picture with meshes missing isn't stored, so it's drawn again once they're here.

R18 question 5 said "cached". Today the pictures live in memory for the session (`pictures` map in
`clay.ts`), so a restart draws them again.

- Option: POST the PNG to the disk cache (`disk_cache.rs`, like `/geometry`), keyed by the prefab's
  content key plus a clay version number.
- Ask Max whether it's worth it: about 1–2 s per picture, drawn only when in view.

## Other open issues

- **Cost while editing.** Fixed 2026-12-05 (Max picked A): `git lfs ls-files` was 2.6 s of the
  2.8 s plan; its list is now kept per HEAD + staged blobs (`Repo::lfs_listing`), so a replan after
  an edit takes ~0.4 s on mission-z-2. A HEAD move (pull, checkout) still runs ls-files once (~2.7 s).
  If that feels slow: read LFS pointers from HEAD's tree in-process instead (option B, not picked).
- **Checkout / merge / rebase** don't follow inside the operation. The tab's follow check catches the
  HEAD move right after, which meets B1 (recorded in `decisions.md`). Pull follows inside its own
  run.
- **Overlap heads-up over dialogs.** Fixed 2026-12-05: both heads-ups sit at z-index 19, under
  dialogs (20).
- **The clone dialog's partial clone** checked 2026-12-05: the IPC test
  `a_partial_clone_downloads_the_build_scenes_and_every_shape` clones with `lfsPartial`; the build
  scene's texture and every model come down, the rest stays a pointer, the state has every field, and
  the clone opens partial with nothing to download.
- **The mock has no 3D**, so clay pictures stay placeholders there. Use the real app.

## Working notes

- **Mock** (`pnpm dev`, then `/?mock`; preview config `ui-mock`, port 1420):
  - Open the dialog with Ctrl+K › "LFS downloads". The mock repo starts whole; "Keep only what I
    use" makes it partial.
  - The follow check only runs after a status read: stage a file in the mock to trigger one.
  - The browser tab sometimes loses `?mock` after a resize: navigate back.
  - `find` doesn't match the offer chip by its text; zoom a screenshot instead.
- **Real app without driving the window by hand.** Write a throwaway script under `e2e/out/`
  (ignored) that imports `../app.ts`'s `launchApp({ GITGUD_OPEN: <repo> })`, uses Playwright's
  `page`, and screenshots to `e2e/out/`. Build first with `pnpm tauri build --debug --no-bundle`.
  Delete the script afterwards.
- **Corpus numbers** (mission-z-2, release build):
  - 16.42 GiB in LFS: scenes 2.03, always 0.51, shapes 1.56 (3,336 files), cloud 12.32 GiB;
  - 97 packs; the plan takes 3.0 s;
  - `GITGUD_LFS_CORPUS=<repo>` runs the ignored `plans_a_real_project`, which prints the packs.
- **Unity editor facts** (tested 2026-12-05, 2021.3.39; in `decisions.md`):
  - the editor reimports swapped files when it regains focus;
  - a pointer mesh draws nothing but its object stays in the scene;
  - `LastSceneManagerSetup.txt` is rewritten on every scene open.
