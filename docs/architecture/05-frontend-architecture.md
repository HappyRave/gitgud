# 05 — Frontend Architecture

The UI is a **SvelteKit** SPA (`adapter-static`) written exclusively with **Svelte 5 runes** (`$state`, `$derived`, `$effect`, `$props`). Components render state and invoke typed backend commands; all Git, Unity, and media logic lives in Rust.

## State Model (`src/lib/`)

```mermaid
flowchart TB
    Page["routes/+page.svelte"] --> Tabs["OpenTabs (openTabs.svelte.ts)"]
    Page --> Lib["Library (library.svelte.ts)"]
    Page --> Jobs["jobCenter (jobs/center.svelte.ts)"]

    Tabs --> Tab["RepoTab (per open repo)"]
    Tab --> Session["RepoSession (session.svelte.ts)"]
    Tab --> Nav["RepoNavigation (navigation.svelte.ts)"]
    Tab --> Extras["RepoExtras (extras.svelte.ts)"]
    Tab --> Conflicts["Conflicts (merge/conflicts.svelte.ts)"]
    Tab --> Edits["HistoryEdits (plan/edits.svelte.ts)"]
    Tab --> Actions["RepoActions (createRepoActions)"]

    Actions --> Staging["actions/staging.svelte.ts"]
    Actions --> Branching["actions/branching.svelte.ts"]
    Actions --> Sync["actions/sync.svelte.ts"]
    Actions --> Props["actions/proposals.svelte.ts"]
```

- **State classes over fat components:** Complex state lives in plain `.svelte.ts` classes under `src/lib/<domain>/` (`OpenTabs`, `Library`, `Activities`, `WorkingSelection`, `PropertyTable`, `PartialDownloads`, `ProposedMessages`). Components consume them via `repoTab()` / `getRepoTab()` context.
- **Getter-safe facade:** `createRepoActions` merges domain action objects using `Object.defineProperties` + `Object.getOwnPropertyDescriptors` so reactive getters are never eagerly evaluated by object spread.
- **Reactivity discipline:** Large arrays/maps replaced wholesale use `$state.raw` (`RepoNavigation.detail`, `PartialDownloads.plan`/`draft`, `JobsDrawer`, `staging.svelte.ts`).
- **Stale-response guards:** Every async effect uses `whileFresh` / `whileFreshAfter` (`src/lib/whileFresh.ts`) or monotonic sequence counters (`RepoSession.read`, `RepoNavigation.{keepSeq,inspectSeq,revealSeq}`, `FindBar`, `PushDialog`, `SidePick`, `PartialDownloads.#seq`, `updates.svelte.ts`).
- **Structured proposal tracking:** `ProposedMessages` tracks staged proposal messages by `proposalId` returned via `Reverted.proposalId` (falling back to `action` only for pre-upgrade op-log entries on disk).

## Rendering & Performance

- **Virtualized lists (`RowList.svelte`, `graph/window.ts`):** History rows (24 px fixed height) and working-copy file lists render only the visible viewport plus overscan. `changes/filter.ts` uses a linear two-pointer `matchGlob` (no catastrophic regex backtracking); `changes/rows.ts` computes folder counts bottom-up in O(N); `changes/selection.svelte.ts` uses a `Map` rank lookup.
- **Graph canvas:** Lanes are computed in Rust (`graph::Layout`) and drawn directly on `<canvas>` alongside truncated branch labels (`middleTruncate`).
- **Lazy viewers (`src/lib/components/viewers/`):** `FilePreview.svelte` lazy-loads viewers (`ModelViewer`, `AudioViewer`, `VideoViewer`, `ImageDiff`, `CurveViewer`, `MaterialViewer`, `TableViewer`, `FontViewer`, `PdfViewer`) through `loadLazyComponent`.
- **Hidden-tab lifecycle:** Mounted inactive repo tabs are hidden with `display: none` (`hidden`), which `document.visibilitychange` does not fire for. `ModelViewer`, `AudioViewer`, and `VideoViewer` each attach an `IntersectionObserver` to stop WebGL rendering or media playback immediately when hidden.
- **Three.js 3D pipeline (`src/lib/model/`, `src/lib/lfs/clay.ts`):**
  - `ModelCache` disposes replaced models/materials; `open.ts` and `load.ts` dispose unshared roots on abort or error.
  - `patches/three@0.187.0.patch` wraps `FBXLoader` blob creation in `try/finally` (verified by `src/lib/model/fbxLoader.test.ts`).
  - `clay.ts` renders card thumbnails with `shareMaterials: false`, removes `webglcontextlost` listeners on teardown, and reuses `raceAbort` from `model/shared.ts`.

## IPC, Errors & Mock Backend

- **Generated bindings (`src/lib/api/bindings.ts`):** Produced by `cargo test -p gitgud bindings_are_up_to_date` with `UPDATE_BINDINGS=1`. Every command (including plugin commands) is listed in `src/lib/api/client.ts::Commands`, enforced by Vitest's `mockCommands`.
- **Typed failures (`src/lib/failure.ts`, `src/lib/errors.ts`):** `Failure` carries `kind`, `files`, `reversions`, `host`, and `job` (populated from `JobError`). UI banners match `kind` and offer targeted fixes (`EXPLAINED`); `inProgress` dispatches abort to rebase, sequencer, or merge accordingly.
- **Mock backend (`src/lib/dev/mock*.ts`):** Running `pnpm dev` with `/?mock` (`?mock=merge`, `?mock=outside`, `?mock&agent`, `?mock&tabs=9`, `?mock&files=9000`) exercises the entire UI in a regular browser without Tauri.
- **Shared utilities:** `raceAbort` (`model/shared.ts`), `pathKey` (`library/filter.ts`, aliased as `rootKey` in `vitals/traffic.ts`), `middleTruncate` (`text.ts`, wrapped by `midCut` in `graph/labels.ts`), `whileFreshAfter` (`whileFresh.ts`).
