# Release and dev channels: plan

Status, updated 2026-12-30: live on `dev` and `main` (see [`ARCHITECTURE.md`](../ARCHITECTURE.md) and [`docs/architecture/07-build-release-and-testing.md`](architecture/07-build-release-and-testing.md) for current details). Design verdict
R22 in `docs/lab/decisions.md`. Labels: **decided** (Max, 2026-12-14), **pick** (Claude's pick,
waiting on Max), **verify** (spike before relying on it).

## What exists today

- One branch, `main`, unprotected. Every push runs `ci.yml`; a `v*` tag runs `release.yml`
  (checks + build in parallel, then `publish.ps1` makes the GitHub release, marked Latest).
- `release.ps1` bumps five version files on `main`, commits `Release vX`, pushes an annotated tag
  whose message is the notes. 31 tags so far; 0.7.1 → 0.9.1 in five days.
- The updater has one endpoint, hard-coded in `tauri.conf.json`:
  `releases/latest/download/latest.json`. **Every installed copy asks that URL forever**, until it
  updates to a build that knows better.
- Notes: a one-paragraph summary (update popup) plus commit subjects or a changes file (release body).
  The site's Changelog page renders release bodies from the GitHub API with `marked` at build time.

## Requirements

Decided:

1. A **Release** and a **Dev** channel, chosen in Settings, with a robust switching procedure.
   **Anyone can opt in to Dev.**
2. Release builds are built and published by GitHub Actions only.
3. Dev builds are built **only when Max asks**, and Max says each time whether **locally or remotely**.
4. `main` is PR-protected; `dev` takes direct pushes.
5. Maintained, VS Code-style changelogs: short notes per dev build; rich notes with images per release.
   **Both come from `.md` files in the repo**, and both are shown in the app and on the website.
6. **Going from Dev back to Release is always possible**, including down to an older release.
7. Release tooling moves from PowerShell to **TypeScript** (Max: "if there are advantages and no big
   drawbacks, why stay on PowerShell?"). Advantages: vitest tests on the version and notes rules (the
   stack the app already has), types, and one changelog parser shared by the scripts, the app build and
   the site. Drawbacks: none big; Node is already required by pnpm, Node 24 runs `.ts` directly (as
   `e2e/site-shots.ts` does), and git / gh / cargo are spawned as before.

Added by Claude, accepted with the plan:

8. **A dev build never becomes Latest.** Dev releases are GitHub prereleases; publishing verifies that
   `releases/latest` still serves the release build. Otherwise every 0.9.1 user gets a dev build.
9. **Existing installs keep working.** The release channel keeps publishing at today's URL.
10. **Dev users get releases too.** The dev manifest always serves the newest of dev and release, so a
    tester never sits on an older dev build when a newer release exists.
11. **Every shipped build comes from a pushed commit.** No dev build from a dirty tree or an unpushed
    commit, local or remote. Force-push on `dev` is blocked.
12. **Same commit, same version, whoever builds it.** The second publish of a version sees the release
    exists and stops.
13. **Older builds read newer files.** Req. 6 means an older release runs on files a newer dev build
    wrote: `library.json`, `jobs.json`, the op log, `merge.json`, `rebase.json`, `lfs-partial.json`,
    `git.json`, disk caches, prefs in localStorage. Audited and fixed **before** the channel switch
    ships (step 3), then kept by a rule and a test (see Downgrades).
14. **A hotfix path.** A bug in a release while `dev` holds unfinished work: branch from the release
    tag, PR to `main`, release, merge `main` back into `dev`.
15. **The build says what it is.** Version and channel visible in the app, and some mark on a dev build
    so screenshots and bug reports show it. UI goes through a design round.
16. **The updater is tested.** Channel choice, manifest choice and version rules in plain Rust with unit
    tests; e2e against a local update server (`GITGUD_UPDATE_ENDPOINT`, debug builds only), including
    a switch from Dev down to Release.
17. **Prune dev releases.** Keep the newest ~20 dev releases and their tags; delete older ones (their
    notes stay in the repo).

## Branches and protection

- `dev`: where all work lands. Ruleset: no force-push, no deletion. Direct push allowed. CI checks on
  every push (cancel-in-progress, as now).
- `main`: what's released. Ruleset: PR required (0 approvals, solo), status check `checks` required,
  no force-push, no deletion. Merged with **merge commits** (pick): squash would leave `dev` and
  `main` with different histories and every later PR would conflict.
- Tags: a ruleset stops anyone moving or deleting release tags (`v*`, excluding `v*-dev.*`). A
  personal repo can't name GitHub Actions as a bypass actor (2026-12-14), so creating one stays open;
  only `release.yml` does. Dev tags are created by the local script too.
- Project rule: Claude commits and pushes to `dev` in gitgud, never `main` (overrides the global
  "commit straight to main"; filed in this repo's `CLAUDE.md` with step 1).

## Versions

- Release: `X.Y.Z`, held in the three version files (`package.json`, `src-tauri/tauri.conf.json`, and root `Cargo.toml`'s `[workspace.package]`).
- Dev: `X.Y.Z-dev.N`, **computed, never written to the version files** (pick):
  - `N` = `git rev-list --count` of the commit built. Monotonic on `dev` (no force-push), and the
    same for a local and a remote build (req. 12).
  - `X.Y.Z` = the version files' version if it isn't released yet (a release PR is open), else the
    newest published release with patch + 1. A dev build is always above every published release
    and below the next one (`0.9.2-dev.1450` < `0.9.2` < `0.10.0`).
  - Injected with `tauri build --config '{"version": "..."}'`; `gitgud-cli` supports `--version` / `-V` reading the version set at build time.
- **verify**: Tauri's NSIS bundler accepts a prerelease version (MSI wouldn't), and the passive
  installer installs over a newer installed version (needed for req. 6).

## Pipelines

All release tooling is TypeScript under `scripts/release/` (version rule, notes, build, publish,
prune), vitest-tested, called the same way from a terminal and from the workflows, so local and remote
can't drift. The PowerShell scripts go once their replacements land.

### Dev build

`pnpm dev-build --local` or `pnpm dev-build --remote` (one of the two is required, no default, req. 3):

1. Preflight: on `dev`, clean tree, `HEAD` pushed or only ahead (pushed by the script).
2. Notes: takes `docs/changelog/dev/next.md` (written by hand or by Claude; if missing, the script
   drafts it from the commit subjects since the previous dev build and stops so it can be read),
   moves it to `docs/changelog/dev/<version>.md`, where `<version>` is the one the notes commit will
   get, commits `Dev build <version>`, pushes.
3. Build that commit:
   - **Remote**: `gh workflow run dev.yml --ref dev`. `dev.yml` (`workflow_dispatch`): checks + build
     in parallel, then publish. Runs on the `dev` ref, not a tag, so it reads the Rust cache `dev`
     pushes save (a tag can only read the default branch's caches); this retires the
     `release-cache` job.
   - **Local**: fmt / clippy / cargo test / svelte-check / vitest / coverage / site check & test (`--e2e` adds `pnpm e2e`, which Actions
     runs nightly in `e2e.yml`, not in a build), build with the local key (`%USERPROFILE%\.tauri\gitgud.key`), publish from the PC
     via `gh`. Must run outside the Claude app (the MSIX `%LOCALAPPDATA%` NSIS cache problem).
4. Publish (shared): fails loud unless `docs/changelog/dev/<version>.md` exists at that commit; stops
   if the version's release exists; tag `v<version>`, prerelease with installer / portable / sig and
   the notes as body ("Built locally" or "Built by GitHub Actions"); re-uploads `latest.json` to the
   fixed prerelease `channel-dev` (`releases/download/channel-dev/latest.json`); prunes old dev
   releases (req. 17); triggers the Pages build.

**Nightly**: at 01:23 UTC `e2e.yml` tests `dev`, unless its newest commit (a Dev build's notes aside)
carries the `E2E` status of an earlier run, passed or failed. When E2E and the Rust coverage pass, it
runs `pnpm dev-build --remote --nightly --sha <the commit tested>`: the same Dev build, with the notes
left as drafted unless `next.md` is committed. No build if `dev` moved on during the tests or has
nothing new since the last dev build. By hand: `gh workflow run e2e.yml -f dev-build=true`.

### Release

1. `pnpm release -Version 0.10.0` on `dev`: preflight; checks `docs/changelog/next.md` (summary
   present, every image exists); moves it to `docs/changelog/0.10.0.md`; bumps the version files and
   `Cargo.lock`; commits `Release v0.10.0`; pushes `dev`; opens the PR `dev` → `main` with the notes as
   its body.
2. The PR runs `checks` and builds the installer as an artifact, a last thing to install by hand.
3. Max merges.
4. `release.yml` on push to `main`: if the versions' tag doesn't exist, checks + build, then tags the
   merge commit, publishes the release as Latest, updates `channel-dev`'s `latest.json` too (req. 10),
   verifies both endpoints and that Latest is this release, triggers the Pages build.

Hotfix: `hotfix/<name>` from the tag, `pnpm release -Hotfix` opens its PR to `main`, then the script
offers to merge `main` back into `dev`.

## In the app

- **Channel setting**: Release | Dev, beside the update checks in Settings (layout by design round).
  Saved in prefs; unset means "the channel of this build" (a dev version → Dev), so a dev installer
  downloaded from the site stays on Dev.
- **update_check(channel)** builds the updater with that channel's endpoint
  (`updater_builder().endpoints(..)`, in tauri-plugin-updater 2.14). Skip-this-version is per channel.
- **Switching**:
  - Release → Dev: check at once; the newest dev build is always newer, a normal update offer.
  - Dev → Release: check at once. A newer release is a normal offer. If this build is newer than the
    latest release, two choices: install that release now (a downgrade, allowed through the updater's
    `version_comparator` for this one install), or stay on this build until a release overtakes it.
    Both always available (req. 6); which one is the default is for the design round.
  - Repos are never touched; settings and the Library are shared by both channels.
- **What's new**, in the app (decided): after an update, the first launch offers the new version's
  notes (VS Code opens them in a tab), and Settings can open them any time. It shows the release notes,
  and on Dev the dev builds' notes since the last release too. Rendered at build time with `marked`
  from the repo's `.md` files into a bundle the app ships (no runtime markdown dependency, works
  offline); images load from the site, alt text offline (pick: keeps the installer small).
- Portable copies follow the channel the same way and get the release page instead of an install.

## Downgrades (req. 13)

- Audit every file gitgud writes: what an older build does with a newer file. Fix each so the older
  build either reads it (serde ignores unknown fields; new enum variants get a fallback or the entry is
  skipped with a logged error) or refuses it loudly without overwriting it (as an unreadable Library
  already is). Disk caches: keys already include the app version, so an older build misses and
  rebuilds.
- Rule, filed in `CLAUDE.md`: a persisted format only gains optional fields; anything else bumps the
  file's own format version, which older builds refuse without writing.
- Test: fixtures written by the newest format, read by the reader as of the last release (a core test
  per file).

## Changelogs

Files (decided: all notes live in the repo):

```
docs/changelog/
  next.md                  the release in the making
  0.10.0.md                one file per release
  media/0.10.0/*.png|webp  its images
  dev/
    next.md                the dev build in the making (optional; drafted if missing)
    0.9.2-dev.1450.md      one file per dev build
```

Release notes (VS Code style):

- Shape: front matter (`version`, `date`), a one-paragraph summary (the update popup, the site's
  lists), highlights with screenshots or short clips, sections by area (History, Working copy, Unity,
  LFS, …), Fixes, Under the hood.
- Maintained as work lands: a user-visible change on `dev` updates `next.md` in the same task, as
  `CLAUDE.md` is today. The release script refuses an empty one.
- Screenshots: through the `e2e/site-shots.ts` tooling where a shot can be scripted (both themes;
  GitHub's `#gh-dark-mode-only` / `#gh-light-mode-only` pick the right one), by hand otherwise.

Dev notes: a few lines per build; drafted from commit subjects when not written.

One parser (`scripts/release/changelog.ts`) reads these files for every consumer:

- GitHub release body (images as absolute site URLs, plus the Downloads table as now);
- the update popup (summary for a release; the short list for a dev build), via `latest.json`'s notes;
- the in-app What's new bundle;
- the site: Changelog page with Release | Dev, built from the files instead of the GitHub API (the API
  stays only for download links), and a Dev download on the home page for those who opt in.

## Order of work

The first build that knows about channels has to reach users as a normal release through today's
pipeline, before anyone can be on Dev.

| # | Step | Ships as |
|---|---|---|
| 0 | Spikes: NSIS prerelease version and passive downgrade; Actions cache on a `workflow_dispatch` dev run | — |
| 1 | `dev` branch, rulesets, `ci.yml` on `dev` pushes and PRs to `main`, caches from `dev` and `main`, project rule in `CLAUDE.md` | config |
| 2 | TypeScript tooling: version rule, changelog parser, dev build (local + remote), `dev.yml`, `channel-dev` manifest, prerelease guard, pruning | first dev builds (Max, via a dev installer) |
| 3 | Persisted-format audit and fixes (req. 13), then the app: channel setting, endpoints, both switch directions, version + channel shown, updater e2e | a release through today's pipeline |
| 4 | Release via PR (`release.yml` on `main`), hotfix path, PowerShell scripts removed | the first PR release |
| 5 | Changelog files for release notes, What's new in the app, site Changelog with Dev | the next release |

Steps 1–2 change nothing for users. Each step updates `CLAUDE.md`'s Updates section as it lands.

## Where it stands

Built, with tests (2026-12-14): the TypeScript tooling (`scripts/release/`: `devBuild.ts`,
`release.ts`, `build.ts`, `publish.ts`, `ci.ts`, `setupGithub.ts`; `release.test.ts`), the workflows
(`ci.yml`, `dev.yml`, `release.yml` on `main`, `pages.yml` after both), the updater's channels and
going back, the persisted-format check (`library.json` refuses a newer format; forward-compat tests for
the Library, op log and partial-LFS state), Settings › Updates (C1 + S3), the dev chip (M1), the
What's new tab (W1), `docs/changelog/`, and the site's Changelog with Release | Dev. The PowerShell
release scripts are gone; `package-portable.ps1` takes `-Version`.

Since then: `dev`, the rulesets and the first dev builds (0.9.2-dev.354 on, local and remote), and the
updater's e2e (2026-12-16, `e2e/updater.test.ts`): a dev build updating, choosing Release, going back,
a wrongly signed installer refused, a release build choosing Dev. The installer there is a stand-in that
only records its arguments.

Not done:

- Spike, needs Max: the real installer replacing a newer dev build with the release (a passive
  downgrade), tried on an installed copy from Settings › Updates.
- Older dev builds' job history: `jobs.json` from a newer format is dropped, then rewritten (minor).

Still to decide: the `dev-build` / `--local` / `--remote` names (Claude's pick, unchanged).
