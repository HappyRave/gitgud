# Frontend

Svelte 5 runes only (`$state`, `$derived`, `$effect`, `$props`). Components call commands and render; logic belongs in Rust.

## State

- State a component would otherwise hold lives in a class in `lib/`, given its props as getters: `OpenTabs`, `Library`, `Activities`, `WorkingSelection`, `PropertyTable`, `PartialDownloads`. The component renders it.
- Repo tab components reach shared state (`RepoTab`) via `repoTab()` / `getRepoTab()` (`$lib/repo/context.ts`).
- `RepoSession.present` drops stale reads (`read` counter); `presentRefs` skips worktree scans for ref-only ops; `extrasRevision` debounces slower panel reads (250 ms) on the active tab only.
- `revisionFilterFor` is pruned via `forgetRevisionFilter` when a repo session closes.
- An effect that reads returns `whileFresh(...)` (`whileFreshAfter` to wait for a pause), so an old answer never shows.
- A new preference is one line in `STORED` (`prefs.svelte.ts`).

## Styling

- Tokens from `src/app.css`, `:root[data-theme="dark"]`, `--z-*` layers.
- Shared classes: buttons (`.pri`/`.bad`/`.outline`/`.ghost`/`.chip`/`.link`/`.bare`, `.run`, `.seg`, `@layer press` ripples), `.cut` (one ellipsized line), `.drawered` (a narrow window's sidebar).
- `src/styles/viewers.css`; `src/styles/tuck.css` (`.tuck` + `.tucked`: a bar's piece folding away).
- Icons are SVG `<Icon>` on an 11 px grid.

## Shared pieces, before writing a new one

- Shells: `ModalShell`, `ViewerFrame`, `PaneGuard`, `FileDiffPane`.
- Controls: `Splitter`, `Seg`, `RowList` (file rows, drawn as they scroll near), `PickList` (a field's list worked by the arrows), `Transport` and `CaptionParts` (viewers).
- Behaviour: `dismissOnOutside`, `anyModalOpen()`, `LayoutMorph`.
- Text: `fileName`/`repoName`/`middleTruncate` (`$lib/text.ts`), `LongText` (a line or value past `LONG_TEXT` characters, cut with "Show more").
- Async & keys: `raceAbort` (`$lib/model/shared.ts`), `pathKey` (`$lib/library/filter.ts`).

## Tests (vitest + jsdom)

- Tests run in a new random order each time (the run prints its seed). `setup.ts` resets prefs, storage and timers after each, and fails one that called `console.error` or an unmocked command.
- `mockCommands` (`$lib/test/ipc.ts`) rejects unmocked commands: every new command (incl. plugin commands) goes in `Commands` in `$lib/api/client.ts`.
- `app()` (`$lib/test/page.ts`, with the shared page setup) answers reads only, so a test names each write it expects.
- `fakeRepoTab()` (`$lib/test/repoTab.svelte`) is for context components, and throws on state no test gave a value.
- `mountLive` (`$lib/test/liveProps.svelte.ts`) is for single-prop reactivity tests.
- The settings window's reads are in `$lib/test/settings.ts` (`SETTINGS`).
