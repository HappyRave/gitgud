# Design decisions

Verdicts from the lab rounds (`docs/lab/index.html`), newest first. Each entry: date, Max's words in
quotes, what came with it, and what isn't applied yet. Feeds the decision log in `docs/spec.md`.

## Wording audit (2026-12-30)

Page: `docs/lab/wording.html`. Brief (Max): "I find some of the description and info text in gitgud
quite infantilizing". Verdict (Max, 2026-12-30): "Apply all", "All 140 entries, with my picks on the
two open questions, tests updated" ("my picks" are Claude's).

- **Decided:** W1 to W140, and the style behind them: the fact, then its consequence, once; no
  reassurance, no coaching, no "you"; standard git and Unity terms; empty states are "No X".
- **Decided (Claude's picks, same verdict):** "conflict" replaces "clash" in the merge by property
  table (the code keeps `clash`); notices keep their undo hint, shortened to "· Ctrl+Z to undo".
- **Reverses:** the R2-A banner's "nothing changes until Start" (W67, now "Editing history of … · not
  applied") and R12's "What B brings" (W78, now "Changes in B").
- **Claude's calls, built:** the same wording in a few texts the page didn't list: the abort buttons of
  a cherry-pick and a revert, the LFS "Not downloaded" filter, the Windows notifications for LFS files.
- **Not covered:** the website, the release notes, and the CLI and MCP messages.

## UI review, third pass (2026-12-30)

Round: `docs/lab/ui-review-3.html`. Brief (Max): "Pull up all screenshots or renderings of the
application and review them from any issues of readability, UX, UI, things appearing under things".
Verdict (Max, 2026-12-30): "Go with your picks", "I build all 9 picks and 21 fixes; your slot heights
stay placeholders".

- **Decided (Claude's picks):** U24 A (merge by property: the columns share the width, Base joins the
  name in a narrow pane), U25 A (in a short window a commit's diff opens over its list, Esc comes back),
  U26 B (the jobs drawer stops at the inspector), U27 A (smaller Staged and Changes slots, so the diff
  is bigger), U28 A (the line beside Commit says what's missing), U29 A (each side's button sits on its
  picture), U30 A (Undo's text gives way before the repo's and branch's names), U31 A (four key hints
  that fit, one Stash button), U32 A (nothing under 10 px).
- **Decided (Claude's answers to the open questions, same verdict):** the drawer stops at the inspector
  in every window; 10 px is the floor everywhere; gitgud is held to 853 × 533 (150 % text in the default
  window), with an e2e test; the README's and the website's pictures are retaken after the fixes.
- **Placeholder:** U27's heights, 88 px for Staged and 144 px for Changes. Not Max's numbers yet.
- **Not chosen:** U24 B (Result pinned), U25 B (the card folds), U26 A (the diff folds away), U27 B (a
  bigger default window), U28 B (a live button), U29 B (slim cards), U30 B (Undo without its text),
  U31 B (keycaps and "?"), U32 B (plain dots).
- **Built:** the 9 redesigns and the format fixes F41–F61.
- **Claude's calls, built:** with less than 400 px for the jobs drawer, its list goes over the selected
  job. A window that shows one pane at a time or stacks them, a merge and Compare keep the drawer across
  the whole width: they have no inspector beside it. A picture with no preview keeps the cards of U29.

## R25 · Undo after outside changes (2026-12-28)

Round: `docs/lab/undo.html`. Brief (Max): "when I'm using it, I often get 'Repo modified outside
gitgud' or others errors of this type", then "Mock it up first: lab page variants of the button and op
log with outside changes, no code". Verdict (Max, 2026-12-28): "All your picks", "Build B1, P1, the
quiet line and the messages, and make Restore check first".

- **Decided, B1 Grey, with the reason:** when undo can't work, the button keeps its place, is greyed,
  and its label says why ("Can't undo: 84 commits since"). A narrow window keeps only the grey icon.
- **Decided, P1 The line:** each run of outside changes is one dashed line in the op log, which unfolds
  to the newest three. Entries below the first are dim and lose Undo and Restore; one that moved no
  commit keeps "Restore files".
- **Decided, the quiet line:** Ctrl+Z on a dead undo answers with one line in the status strip, not an
  error, and opens nothing.
- **Decided, the messages:** one per cause, the same in the button, the strip and the op log.
- **Decided, Restore checks first:** "Restore whole repo to…" checks every step before it moves
  anything, where it used to stop halfway.
- **Unchanged:** what undo refuses, and Redo's button (its refusals use the new messages).
- **Not chosen:** B2 Quiet, B3 The door, B4 What still works, P2 One timeline, P3 In reach, P4 The rail.
- **Built (2026-12-28):** as decided, except that the "Outside gitgud (reflog)" section stays, where
  the round's page dropped it: it is the only way in gitgud to a commit an outside reset left behind.
  Claude's calls: a line shows no time when its commits are older than the action above which they came
  (a pull), and the edited-file message is worded for any action.
- **Known limit:** a file an action itself left changed, then edited again, isn't seen until Ctrl+Z,
  which refuses in the error banner.

## R24 · Approving a proposal (2026-12-28)

Round: `docs/lab/approve.html`. Brief (Max): "aproving a proposal should only prefill the commit, not
do a commit (although a small checkbox in the proposal page to also directly commit should be nice,
mock it first)". Verdict (Max, 2026-12-28): "All your picks", "Build A: checkbox beside the button,
remembered, proposal leaves the Inbox on Approve".

- **Decided, Approve:** stages the proposal's files, opens the working copy and fills in the commit
  message. Nothing is committed, and the proposal leaves the Inbox.
- **Decided, A Beside the button:** a "Commit right away" checkbox left of Reject and Approve, off the
  first time, then remembered. Ticked, the button says "Approve & commit"; Ctrl+Enter does what the
  button says.
- **Decided, S1:** a message already typed stays, and "Use the proposal's" is offered.
- **Decided, S2:** files already staged stay staged, and the proposal's join them.
- **Decided, S3:** with other files staged, the checkbox is off and says to unstage them first.
- **Decided, S4:** undoing an approval, staged or committed, puts the proposal back in the Inbox, and
  empties a filled-in message nobody touched.
- **Not chosen:** B and C, the other places for the checkbox.
- **Built (2026-12-28):** as decided. Claude's calls: redo fills the message in again, and a waiting
  agent reads `approved` with `staged: true` until told otherwise, as the later commit isn't tracked.

## R23 · The stats corner, upgraded (2026-12-27)

Round: `docs/lab/vitals.html`. Brief (Max): "I like the little stat window in the bottom right
corner. Id' like it to have more features, history, refreshed ui, snazz it up. Also I'd like to add
network data, and repo composition (percentage of each language used, a bit like github)". Verdict
(Max, 2026-12-27): "all your picks, go".

- **Decided, A Vitals:** each stat is a button with a small trace, and all of them open one panel:
  CPU, memory and network over the last 2 min, 15 min or 1 h, then what moved today, then the caches.
- **Decided, L2 Code | Files:** a language bar first in the strip opens the composition card. Code
  follows GitHub's rule (docs, vendored and generated files left out); Files weighs everything, LFS
  files at their real size.
- **Decided, sampling:** every 2 s while the window shows, every 10 s while it is minimized. This
  changes R8, which paused it.
- **Decided, history:** the last hour in memory only; network totals per repo and day on disk for
  30 days (`traffic.json`).
- **Decided, colours:** our own per language, not GitHub's.
- **Decided, extras:** E1 cause marks under the charts, E2 network totals, E3 choose your stats
  (right-click the corner), E4 disk space of ignored folders, measured on demand.
- **Not chosen:** B Pulse, C Flight recorder, D Repo page, L1, L3, L4, E5 to E8.
- **Built (2026-12-27):** as decided, except that opening a 3D scene leaves no mark under the charts
  and the network stat doesn't say "offline", as gitgud has no signal for either. Claude's calls: the
  panel opens on 15 min, and the card names the top three languages, then Other.
- **Known limit:** git gives no byte count for small fetches (under about 100 objects), so totals
  read slightly low.

## R22 · Release and Dev channels (2026-12-14)

Round: `docs/lab/channels.html`. Plan: `docs/channels.md`. Brief (Max): "a release channel and a
development channel (selectable in gitgud's settings, with a robust procedure on switching
channels)". Before the round (Max): "anyone can opt in", "going from dev to release should be always
possible", What's new "inside the app", notes for dev and release "should come from .md files in the
repo", dev builds "only if I ask. I'm gonna say if it should be local or remote", release tooling in
TypeScript ("if there are advantages and no big drawbacks to typescript, why stay on powershell?").

- **Decided (Max: "C1"):** a Settings › Updates section: Release | Dev segment, one card per channel
  with its newest build, the update check rows moved there from Tools & Diagnostics.
- **Decided (Max: "S3"):** choosing Release takes effect at once and keeps a newer dev build until a
  release passes it; a notice offers "Go back to <release> now…", the only step that asks.
- **Decided (Max: "M1"):** an amber `dev` chip after the name in the title bar; click opens What's new.
- **Decided (Max: "just the dot is okay", Q4):** What's new opens by itself only after a release
  update; a dev update puts a dot on the chip.
- **Decided (Max: "blue and orange are okay", Q5):** Release is lane blue (`--l0`), Dev lane amber
  (`--l4`).
- **Came with it (Claude's picks, not discussed separately):** W1, What's new as a tab (Q4 assumed
  it); S3's portable and failed-check notices; the confirm dialog listing the dev notes since the
  release you'd go back to.

## Code review, backend and UI link (2026-12-15)

Round: `docs/lab/code-review.html` (C71–C95). Brief (Max): "in deep and thorough architectural and code
review of gitgud's backend and ui link". Verdict (Max: "ok with your picks! fix them").

- **Decided (Claude's pick, C74):** the undo log's index copies are compressed (zstd) and kept to 500 MB
  per repo, the newest 50 actions always staying. On top of the 30 days / 2,000 actions rule.
- **Decided (Claude's pick, C73):** an undo that would replace a file another program holds refuses
  before anything moves, and names the file.
- **Decided (Claude's pick):** lists, filters and colours stay in the UI; decisions and git rules go to
  Rust.
- **Decided (Claude's pick):** the order of work: what loses or hides changes, the undo log, the smaller
  bugs, speed, then structure. Duplicates go when a step touches their file.
- **Built:** C71, C72, C73, C74, C75, C83. A failed write announces a change only if it moved something
  (C72), since a download that fails offline is retried at each read.
- **Built (Max: "Yes, C76 to C82"):** C76–C82, except C82's "The pipe is being closed" line: gix passes
  git-lfs's error output straight through, and the released app has no console to show it in. An
  unreadable proposal shows in the Inbox with its reason and Remove, which deletes it for good.
- **Built (2026-12-16, Max: "Yes, C84 to C86"):** C84, C85, C86. Two limits found while measuring: past
  100 files to count, git is asked about everything (it checks each path against the whole index), and
  a system git older than 2.49 still gets one process per predicted commit (it answers only at the end
  of its input).
- **Built (2026-12-16, Max: "Yes, C87 to C90"):** C87, C88, C89, C90. One change from the plan: the
  worktree list is read again each time, without git, instead of kept until `.git/worktrees` changes,
  since that folder stays still when a worktree switches branch or its files change.
- **Known:** 0.9 opens a log written since, but refuses to undo the newer actions and doesn't list
  their files. They work again in a newer build.
- **Built (2026-12-16, Max: "Yes, C91 to C95"):** C91–C95, in the order C94, C91, C92, C93, C95. Two
  changes from the plan: the notifications' wording and the window-focus check stay in the UI (C91), and
  "Commit, then pull" stays two commands (C92), since as one the commit would only show once the pull
  ended. "Commit, then pull" and "See their change" now also bring their pane to the front in a small window.
- **Built (2026-12-16, Max: "do the duplicate code work, and test the rust background work"):** the
  page's whole duplicates table, and `e2e/background.test.ts`, which runs C91's background work in the
  real app against a local git server. Run once at the real pace too: fetches came 120 s apart.
  Not covered: a real LFS lock server, the Unity editor itself, and the Windows notifications.

## UI review, second pass (2026-12-15)

Round: `docs/lab/ui-review-2.html`. Brief (Max): "a deep review of the UI ... Focus also on clarity of
context menus, fluidity of the app, and readability". Verdict (Max: "Go with your picks", "fix
everything, and commit along the way for each defect fixed").

- **Decided (Claude's picks, Max: "Go with your picks"):** U13 A (menus name the thing once, as a
  heading, then grouped actions), U14 A (every row answers a right-click), U15 A (an entry that can't
  run stays, greyed, with the reason), U16 A (the toolbar's branch pill opens a branch picker), U17 A
  (a file's history shows the change under the list), U18 A ("+N" on a commit opens its refs), U19 A
  (a broken pane fails alone, B's crash page behind it), U20 A ("Stash and switch" in the banner),
  U21 A (no control floats over a viewer, one Expand), U22 A (only clashes are boxed), U23 A (a text
  size setting, also Ctrl + / − / 0).
- **Decided (Max: "'new branch from it' can just become 'branch'"):** that entry reads "Branch…".
- **Decided (Claude's answers to the open questions, same verdict):** an entry that never makes sense
  for a row goes away, one that only can't run now stays grey with its reason; the picker's shortcut is
  Ctrl+Shift+K; the stash of "Stash and switch" is shown when you return to its branch, never applied
  by itself; the text size stays at 100 % by default.
- **Built:** all of it: the 11 redesigns, the format fixes F25–F40 and the code findings C55–C70, a
  commit per defect or pair of related ones.
- **Claude's picks, built:** the one ⤢ opens a file over the lists first, then fills the window (U21);
  once a clash is picked, the side passed over loses its coloured frame (U22); the text size goes in
  steps of 10 % and takes the icons, rows and the window's smallest size along (U23).

## UI review · Every view (2026-12-14)

Round: `docs/lab/ui-review.html`. Brief (Max): "a deep review of the UI ... see how every page, every
component, every view really looks like, and find issues". Verdict (Max: "go with your picks", "Fix
all the code issues too"), with four questions answered.

- **Decided (Claude's picks, Max: "go with your picks"):** U1 B (diff bar: one row, icons, the rest
  in ⋯), U2 A (first label cut in the middle, then +N; the message keeps 40 %), U3 B (settings
  search, the rail follows the scroll), U4 A and U5 A (grouped menus), U6 A (one commit box, summary
  pinned with its count, a splitter for its height), U8 A (the overlap toast asks, the line reminds),
  U9 A (banner with Retry and Show log, the strip only marks), U10 A (Smart Merge set up from the
  Unity file's own bar), U12 B (a clean working copy offers Push or Amend).
- **Decided (Max: "B", Q1):** U7 B. A file opened wide puts its diff over the lists, Esc brings them
  back. An empty Staged list does not fold: R13-B's fixed slots stay.
- **Decided (Max: "B", Q2):** U11 B. An empty Library lists the repositories already on this PC.
- **Not now (Max: "don't fix yet", Q3):** F12, the light theme's contrast, and a round for the lane
  colours. Nothing there changes.
- **Decided (Max: "dialog naming", Q4):** forcing someone else's lock open asks in a dialog that
  names the person.
- **Built:** all of it, the format fixes (F12 aside) and the 54 code findings included.
- **Claude's picks, built:** U11 looks in the usual folders (Projects, repos, source/repos, dev, code,
  git, src, GitHub, workspace, under home and Documents) and Sourcetree's list; GitHub Desktop's own
  list is a browser database, so only its default clone folder is covered. U6's summary count turns
  after 72 characters. U12's panel also offers Pull and Publish when those are what's left to do.

## Staging feedback · Ticks, List and Tree (2026-12-11)

Round: `docs/lab/ticks.html`. Brief (Max): "since staging/unstaging takes significant time, I'd like
the ticks tree / checkbox to show some staging/unstaging animation feedback so that the user knows
something is going on".

- **Decided (Max: "ghost ticks"):** A. A box whose stage / unstage is on its way shows where it's
  going at once, breathing (1 s, 30–85 %) until the write lands, then settles with a 220 ms pop; a
  folder's box passes it to every box under it. A failed write puts the box back.
- **Decided (Max: "yes", Q1):** stage and unstage stay live while a write runs; each click queues.
  Discard, lock and conflict actions still wait.
- **Decided (Max: "yes", Q2):** List and Tree get it too. **Claude's pick, built:** they have no box,
  so the pending file's row (letter and name) breathes.
- **Placeholders, not tuned:** the 1 s breath, 30–85 %, the 220 ms pop.

## Press feedback · Every button (2026-12-11)

Round: `docs/lab/press.html`. Brief (Max): "subtle visual feedback when any button is pressed ...
all buttons (be it a full fledged button with border et al, a pill, or just clickable text)".

- Round 1 (A darken, B darken + sink, C inset, D shrink, E ripple). Max: "I like B, but the idea of
  a ripple is enticing. I love Android ripples"; E was broken in the lab (fixed in round 2).
- **Decided:** BR2. Max: "Go with BR2, but keep an easy, single source internal setting ... to
  disable the sink if I want to later". A ripple grows from the press point to the centre (300 ms),
  finishes growing after a quick click, then fades (220 ms); Space / Enter from the centre; a
  circle 8 px wider than icon-only `.ghost` / `.bare` buttons; a one-device-pixel sink while held,
  except list rows and segments. The switch is `PRESS_SINK` in `$lib/press.ts`. Built.
- **Placeholders, not tuned:** 300 / 220 ms, ripple at 12 % of the text colour (20 % on `.pri`).
- **Claude's picks, built:** buttons only (not graph rows, tabs or menu items that aren't
  `<button>`s); segments don't sink (the lab's text said so; its specimens did sink); drag handles
  (`.handle`, `.v-swipe-handle`) get nothing.

## Icons · On the text's centreline (2026-12-10)

Round: `docs/lab/icon-fit.html`. Brief (Max): "redrawing icons to work with our text, instead of
drawing the text at weird font sizes"; "pixel perfect text with sharp icons, and perfect alignment,
every time".

- **Decided:** icons are refitted per screen scale to device pixels and placed so their ink centre
  lands on the label's capitals; text stays the fixed reference. Built (`iconFit.ts`,
  `iconOutline.ts`, `iconPlace.ts`, `Icon.svelte`, re-fit on a scale change, `e2e/icons.test.ts`).
- **Claude's picks, built** (Max: "mark the docs"): Q1 A, strokes 1 px at 100 / 125 %, 2 px at
  150–200 % (`strokeFor`); Q2 A, a lone "−" of the wrong parity stays thin, half a pixel off;
  Q3 A, round line ends.
- **Built (2026-12-10, Max: "Continue with this", "make sure everything is pixel perfect and
  sharp in all the UI"):** labels centred on their boxes. Every line box is rounded to whole device
  pixels (`src/build/deviceLines.ts`, a PostCSS plugin: each `font` / `line-height` sets `--lh`,
  rounded against `--dpx`; literal px box sizes rounded too). A box whose height and the capitals'
  height differ in parity is drawn 1 device px shorter, layout keeping the nominal size through
  margin-bottom (Max: "Shrink 1 px"). Shared sizes are fitted once per scale (`$lib/buttonFit`:
  buttons, banner buttons, `.grp`); boxes with their own CSS use `capFit` / `capFitRows` /
  `snapTop` (`$lib/capFit`): toolbar pills, sidebar rows and small actions, type chips, graph ref
  labels, the Date | Ancestor toggle, job indicator, file-row tags, overlap marks. Measured 0
  device px off at 100–200 % for all of those.
- **Claude's pick:** list rows and table rows (`tile`) keep their height so stacked fills meet;
  when the parity differs their capitals sit half a device pixel high (Sidebar rows at 100 / 125 %,
  the merge table's rows).
- **Left as decided:** the title bar (tabs, hints, window buttons: N2 / H4 pixel tuning).
- **Built (2026-12-11, Max: irregular list bars are "inacceptable"):** the merge table's chips and
  Edit buttons are fitted too. Evenly spaced parallel lines (List, Tree) keep one whole-pixel step;
  three 1 px bars have an odd ink height, so on even capitals they sit half a pixel off, as the
  lone "−" does. Comparison with 0.8.1, measured at 100–200 %: `docs/lab/pixels.html`. Guarded by
  `e2e/centring.test.ts`.
- **Fixed (2026-12-11, Max: "Fixing it once should fix it everywhere"):** 0.8.2's
  `button:has(> .ab) { align-items: baseline }` dropped every repo pill's name 4 px and Pull / Push
  icons 3–6 px whenever a count showed; the tests ran on a repo with no remote and hid counts and
  keys. Now one shared rule: a label and its count or key hint go in a `.run` (baseline inside, as
  tall as the label), and the 1 px `.k` nudge is gone (31 buttons moved into runs). Both pixel tests
  run on `e2e/states.ts` (unpublished, diverged with counts and Undo, a dialog) and measure counts
  and keys against the label's baseline; run against the old toolbar they fail on exactly the bugs
  Max saw.

## Icons · Settings sliders and fitter rules (2026-12-11)

Round: `docs/lab/gear.html`. Max: "the setting icon looks bad", the warning triangle "looks sad",
"Fix icons please"; then "I like the classic gear icon, but none of them look good. So maybe let's
try sliders?", "the sliders have different sizes on certain resolutions".

- **Decided (Max: "I like s4"):** Settings is two sliders with ring knobs (`settings` in
  `$lib/icons.ts`, title bar). The gear stays for maintenance jobs (Claude's pick: not asked).
- **Built, fitter rules (`$lib/iconFit.ts`):** a fill's corner between two slanted edges keeps its
  exact place (a triangle's tip no longer leans half a pixel); a filled rectangle keeps one device size
  and only its centre is snapped (equal knobs, dots, bars stay equal and evenly spaced); a filled knob
  or a ring centred on a stroke line takes that line's centre, its size the stroke's parity (a ring's
  even), shrinking between two sizes; a square block stays square; equal circles in a row (the ⋯ dots,
  uneven at 100 %, Max: "the three dots are not regularly spaced") keep one step. Clock and commit now keep their
  ring on its line and can sit half a pixel off the text, as a lone "−" does.

## Audit · Buttons (2026-12-10)

Round: `docs/lab/buttons.html`. Max: "Go with your picks, and fix the styles".

- **Decided:** the shared button font applies (500 12px; Q1 A); four sizes, base 24 / `sm` 22 /
  `xs` 20 / `xxs` 18 (Q2); `ghost`, `chip`, `outline`, and `.it` as the shared list row (Q3);
  a selected segment is sel + bold (Q4, look 1); a key hint in a flex button drops 1 px onto its
  label's line (F3). Built.
- **Reversed (2026-12-10, Max: "I think I preferred the 400 weight"):** button labels are 400, not
  Q1's 500; a selected segment stays 600 and Sync B's count bold. Buttons sit on `vertical-align:
  top`, so one starting with an icon no longer rides 1 px high. The image diff's modes use the shared
  segmented look (Max: "Use CompareModes"), Pixelated stays a chip.
- **Claude's call, from earlier decisions** (Max gave no pick): primary labels stay 500, only Sync
  B's count is bold (Q5); key hints stay plain in buttons and keycaps in the title bar, as H4
  decided (Q6).
- **Left local on purpose:** the title bar's buttons (pixel-tuned, N2 / H4), History's Find
  button (inherits the header's type), the strip's cache stat and job indicator, Sidebar's rows
  (its `.it` also styles `div` rows), menu-like lists (hover = keyboard highlight), and the
  one-offs listed on the page.

## Sync · Something to pull or push (2026-12-10)

Round: `docs/lab/syncbar.html`. Brief (Max): "I'd like more visibility that there's a pull or push
to do."

- **Decided:** "go with B": the next step lights up. Pull / Push turn primary blue with a bold count
  when owed; diverged, Pull is solid and Push outlined (git refuses the push before a pull); a
  branch with no upstream shows a lit **Publish** (unlit when there's no remote). The branch pill
  drops its ↑↓ and names the upstream in its tooltip. Built. C (bubble), D (words in the pill) and
  E (one Sync button) not taken.
- **Not taken:** T (ahead / behind in the repo tabs), offered as an add-on.
- **Reversed (2026-12-11, Max: "put them back"):** the branch pill keeps its ↑↓ counts beside the
  lit Pull / Push.

## R21 · Busy bars (2026-12-09)

Round: `docs/lab/busybar.html`. Brief (Max): fetching, staging, unstaging "just show an empty
progress bar that never fills". Cause: the job bars' scoped `.bar { background }` outranked the
global `.job-sweep` and wiped its gradient, so the sweep never drew; even drawn, its band was out of
view ~¾ of the time and for the first 460 ms.

- **Decided:** "let's keep sweep": the same sweep, drawn and always in view (band 32% of the bar,
  image 232%, starting in view). Glint / wave / comet / breathe not taken. Built.
- **Decided:** "no need to cheat": no fill during the strip's 400 ms linger after a job ends.
- **Decided:** a count still at 0 sweeps (`taskFraction` → `null`). Built.
- **Decided:** `LoadingBar` uses the same sweep, also for a value at 0. Built.
- **Decided:** "go with dotted": a queued job's bar is Q1, still dots in faint blue (`.job-queued`),
  in the strip and the drawer. Claude's pick was Q5 (drifting grey dashes), not taken. Built.

## R20 · Hundreds of changed files (2026-12-09)

Brief (Max, 2026-12-09): "Nowadays, with AI, I often end up with dozens, or hundreds of modified
files. Skimming through endless lists of changed files is hard, and error prone." Sam (via Max): "a
file filter, ie only see all the .fbx that changed, or all files that contain 'test'". "The plain,
list of files view should stay, but we should have a selector for a better view." Round:
`docs/lab/changes.html`; answered question by question.

- **Decided:** the selector offers List, Tree (A) and Ticks (C) (Max picked "Tree" for Q1, then
  "Yes, as a view" for C). By type (B), Triage (D) and By time (E) not taken.
- **Decided:** Tree as mocked in A: compact single-child folders, count and +/− per folder,
  Stage N / Unstage N per folder, new files inside their folder, in both the Staged and Changes panes.
- **Decided:** C, one tree where ticked = staged, as its own view ("Yes, as a view"); in that view
  there is no Staged pane. R13-B's two panes stay for List and Tree.
- **Decided:** filter F1, a field plus chips of the changed file types ("F1 field + chips"); F2's
  words (`ext:` / `is:` / `dir:`) work when typed, without a menu (part of the recommended option).
- **Decided:** the filter's text matches the path only ("Path only").
- **Decided:** the filter stays on its repo tab until cleared ("Until cleared, per repo").
- **Reversed 2026-12-09:** reviewed ticks (W1) are removed (Max: "remove the reviewed ticks"). They
  had been decided as kept across restarts per repo in `.git/gitgud` ("Yes, kept across restarts").
- **Decided:** line-endings-only files get a tag, and folders where every file is
  line-endings-only start folded ("Tag + fold"); no Discard N for them.
- **Claude's pick, not asked:** +/− per row and folder (W2), `.meta` folded into its asset (W3),
  header Stage N acting on what the filter shows (W5), the view as one global, remembered choice (W6),
  the selector + filter as a fixed row above Staged, `Ctrl+F` in the inspector focusing the filter.
  The chips row is always drawn (one line, scrolling sideways), not "from 3+ types": R13-B's fixed
  slots don't let a row come and go.
- **Open:** a "Ticked only" toggle for the Ticks view; how the selector folds on narrow inspectors
  (R14); ← / → folding in the tree (mocked, not built).
- **Decided 2026-12-10:** commit (and stash) details get the tree and filter (Max: "I want tree and
  filter in commit details too"): List | Tree shared with the working copy's choice ("Shared"), their
  own filter per repo kept across commits until cleared ("Own, kept"), +/− per file and folder ("Yes,
  add them"), `.meta` folded into its asset ("Fold").
- **Decided:** the Tree icon is B, the indented list (`docs/lab/viewicons.html`; Max: "current one
  is fine, let's keep it"). The first one sat off the pixel grid.
- **Applied 2026-12-09:** `ChangesBar`, `StatusList` views, `$lib/changes/*`, `change_stats.rs`;
  `?mock&agent` shows the lab's agent session.

## R19 · Job center (2026-12-09)

Round: `docs/lab/jobs.html`. Every long run becomes a job in one app-wide list (state, steps, meter,
per-file LFS rows, raw git log); answered question by question, all on Claude's picks unless noted.

- **Decided:** B, the bottom drawer ("B · Bottom drawer"): jobs left, steps / files / log right,
  resizable, same in every tab. A (popover) and C (Jobs tab) not taken.
- **Decided:** S2, stacked bars in the strip ("S2 · Stacked bars"): fixed slot icon | one thin bar per
  running job (max 3, top = the job described, the shown tab's first) | % | phase line | +N (red with
  "!" when one failed). Only the phase line's text changes; it ellipsizes in its own cell.
- **Decided, then reversed the same day:** background jobs (auto fetch, LFS prefetch, commit-graph,
  GUID index, maintenance) on the strip only past 3 s. Now: every background job shows in the strip
  and the drawer, whatever its length (Max: "all background jobs, and all writes, appears in the job
  bar, regardless of time"). The strip keeps `LoadingBar`'s 120 ms fade-in against flashes.
- **Decided:** a second network action on a busy repo queues ("Queue it"): "Push main · after Pull",
  skipped (cancelled) if the job before it fails.
- **Decided:** 3 network jobs at once across repos, the rest "waiting for a slot" ("3 at once");
  background jobs yield to yours.
- **Decided, then reversed the same day:** writes as jobs only past 1 s. Now: every write (stage,
  commit, checkout, discard, merge, rebase…) is a job in the strip and the drawer, whatever its
  length (same words as above), with hook output in its log.
- **Decided:** finished jobs kept on disk for 7 days ("On disk, last 7 days"); failed ones pinned until
  dismissed. Caps (~200 jobs, 2,000 log lines each) are placeholders.
- **Decided:** taskbar button progress, and a Windows notification on failures only ("Taskbar
  progress", "Notify on failures only"; Claude had picked notify on any job > 10 s).
- **Decided:** `Ctrl+J` toggles the drawer ("Ctrl+J").
- **Decided:** no percentage in the strip's line, since the % column shows it (Max: "drop the % from
  the line", 2026-12-09).
- **Claude's pick, built:** Cancel lives in the drawer, not on the strip (S2's slot has none). The
  keep rule: your failures until dismissed, then the newest 200 of your jobs and 50 background ones,
  within 7 days; logs cut to 500 lines on disk. The taskbar leaves out writes and background jobs;
  the failure notification only fires when the window isn't focused.
- **Open:** tab underline / green / red dot per repo tab (B4, drawn, not asked); drawer on short
  windows (R14) as an overlay.
- **Applied** (2026-12-09): all of the above except the open items.

## W3 · From the hero to the graph (2026-12-07)

Round: `docs/lab/website-w3.html`.

- **Decided:** T1, the graph grows up (Max: "T1 graph grows up"; Claude's pick). The hero is a tall
  graph beside the headline; scrolling squeezes it into the History pane, each dot gets its commit
  title, the headline travels into the first commit's title, the details come in from the right.
- **Came with it:** the app view drawn in the round: title bar (brand chip, Home / Changelog / Docs
  tabs, GitHub, Download), History pane as the menu with HEAD following the scroll, commit details
  as the content (features as changed-file rows), status strip. T2 (window zoom) and T3 (assembles)
  not taken.
- **Decided:** keep the dashed "Get gitgud · v0.7.1" row on top and the "Initial commit" row
  (license, credits) at the bottom ("Keep both").
- **Decided:** Changelog tab built from the GitHub releases' notes at build time; no Docs tab yet.
- **Decided:** small screens get a slim top bar with the current commit's title; a tap drops down the
  graph rows; the hero transition squeezes into that bar.

## W2 · The website, git-graph themed (2026-12-07)

Round: `docs/lab/website-w2.html` (A Spine, B Horizon, C Rail, Claude's pick C).

- **Decided:** the site looks like gitgud, in spirit (Max: "I would prefer it to look like gitguds (not
  a 1:1 clone, but the spirit of gitgud"): "the graph and commit titles for the navigation, and the
  commit details for the features, text and images". Closest to C; A and B not taken as such.
- **Open, next round (W3):** "a good way to transition from the hero landing, to the git graph view
  by scrolling down".

## W2 prep · What the website says (2026-12-07)

Outline: `docs/lab/website-prep.html`. Max answered its questions one by one.

- **Decided:** headline "Git, at a glance." (Claude's pick, taken).
- **Decided:** section order as proposed: Hero → Simple → Fast → Intuitive → Under the hood → Unity
  (side branch) → Download → Footer ("Keep as is").
- **Decided:** "Under the hood" keeps all seven groups: History, Merging, Previews, Many repos,
  Remotes, Safety, Agents.
- **Decided:** speed numbers published as they are (README / e2e targets: 10k commits < 300 ms,
  outside edits < 300 ms, 9,000 files staged in 2 s), not re-measured first.
- **Decided:** screenshots from the real app on a demo repo built by a kept script, dark and light.
- **Decided:** MIT license, "Copyright (c) 2026 HappyRave"; the site says open source.
- **W1-A's problem was the words** (Max picked "The words" over look, layout and screenshots). So the
  lanes look and layout are still on the table for W2.

## W1 · The website (2026-12-07)

Brief (Max): "let's build a professional website for gitgud. It's gonna be hosted as a github site."
Same day: source in `site/` of this repo, SvelteKit static, pitched at everyone with Unity as a
bonus, design round first. Round: `docs/lab/website.html`.

- **Rejected:** all three (Max: "I like none of them", "Let's prepare this better").
- **Kept:** the git-graph theme of A (Max: "I like the lanes design, something git graph themed").
- **Decided:** undo is not the headline (Max: "Why you make such a big point for having ctrl z.
  That's minor"). The pitch: "a simple, intuitive and fast git client that has some nice features
  under the hood". So B's and C's undo-first copy and C's Ctrl+Z hero don't come back.

## Find bar that fits (2026-12-03)

Brief (Max): "the findbox has a fixed width, which doesn't play well with resizing … the big empty spot
reserved for the 'X of Y' doesn't look good … reactive … smooth transition … no jumping."
Round: `docs/lab/findbar.html`.

- **Decided:** V1, grow and shed (Max: "Build V1"): the field takes the header's leftover room up to
  340 px with the count inside it, sized for "N of N" so stepping never moves it, the new number
  rolling in. While find is open the header folds "· all branches" below 560 px, the Date | Ancestor
  toggle below 470, the ↑ ↓ buttons below 390 (count becomes `1/3`, placeholder "Find commits"),
  the "History" title below 320, each with R15's 24 px slack. Opening grows the find bar out of the
  Find button. V2 (takes the header) and V3 (second row) not taken.
- **Applied** (`FindBar.svelte` `compact`, `RepoView` `findFolds`). `foldX` now also sets
  `flex-grow: 0`, so a growing piece can't fill free space before its width animates.
- **Motion** (Max: "growing from my click towards the left"; "closing should mirror opening"): one
  right-anchored control whose width eases from the button to the find bar's width, computed up front
  from what the header keeps; the bar is laid out at that width from the first frame and the control
  clips it. Opening cross-fades button → bar in the first 120 ms; closing plays it backwards in
  time: the control and the header pieces coming back run `foldBack` (the fold curve reversed, CSS
  `cubic-bezier(.8, 0, .8, .3)`), the bar kept until the cross-fade in the last 120 ms. Closing on
  the opening's own ease-out read as "mostly vanish instantly, then a ghostly collapse".

## Find hits in the history (2026-12-03)

Brief (Max): "rework a bit the highlight, because it doesn't match too well with the rest of the UI";
find also matches the message body and changed file names. Round: `docs/lab/findhits.html`.

- **Decided:** B, mark the words and tick the row (Max: "Keep B"): only the matched letters are
  marked, an amber tick at the row's left edge, the current match filled solid, a `file` chip on
  rows that matched only through a changed file. C (fade the rest) and D (soft band) not taken.
- **Decided:** merge commits match on their files too, against the first parent (Max: "I'm okay
  with that").
- **Applied** (`Graph.svelte`, `FindBar.svelte`, `Graph::find_in_files`).

## R18 · LFS downloads, redrawn (2026-12-05)

Brief (Max): "the redownload interface in gitgud should have a rework. Be more visual, more
intuitive, and easy to use". Round: `docs/lab/downloads.html`.

- **Decided (2026-12-05):** D2, pack shelf (Max: "D2 Pack shelf"): a card per pack with three clay
  renders of its prefabs, a gauge in the five colours, one line on why it's there and the
  Lean / Auto / All control; D1's donut on top, scenes as chips with a switch and a size, D3's tree
  inside an opened card. D1 (map) and D3 (one list) not taken.
- **Decided (2026-12-05), questions 2–6, each Max's pick of the recommended option:** levels named
  Lean / Auto / All; getting is instant (a raised level downloads at once, progress on the card),
  giving back is gathered into a "Free…" footer button run with Unity closed; a pack starts at the
  first folder under `EXTERNAL_PACKS`, `Plugins` or `DEBUG`, else at `Assets/X/Y`; card pictures
  are three clay 3D renders of the pack's prefabs, cached, built last; sizes keep "GB" for GiB.
  The editor tests (R17 question 8) are Claude's, on the throwaway project.
- **Applied (2026-12-05)** (`LfsDownloadsDialog.svelte`, `$lib/lfs/partial.ts`, `ClayPicture.svelte`,
  `$lib/lfs/clay.ts`). Clay pictures are drawn only from prefabs whose meshes are on disk (not a Lean
  pack, the prefab not in the cloud), since model files are served with LFS's small-file auto-fetch;
  kept in memory for the session, not on disk.

## R17 · Living with a partial repo (2026-12-05)

Brief (Max): "What if I need to use a prop from a pack I hadn't downloaded? How do I know this prop
even exists?" … "I want to really, really flesh out this scenario". Round: `docs/lab/skipped.html`.

- **Decided (2026-12-05):** V2, shapes always (Max: "V2 Shapes always"). A partial repo also
  downloads every model's mesh (`.fbx` / `.obj` / `.blend` / `.dae`, LFS-stored mesh `.asset`;
  +1.56 GiB / 3,336 files on mission-z-2); textures, audio and video still follow the scenes. In
  Unity every prop of every pack keeps its shape, so discovery stays in Unity's Project window.
  V1 (Unity as it is), V3 (prop shelf in gitgud) and V4 (Unity bridge) not taken; V3 stays possible
  later on top.
- **Decided (2026-12-05):** Claude's picks for the base and questions 2–8 (Max: "use you picks"):
  B1 follow on pull, checkout, merge and rebase (add-only); B2 a scene or prefab you save follows
  automatically; B3 LFS files you add or change are never skipped and join "Kept by you" once
  pushed; B4 a scene Unity has open that isn't followed gets one offer per scene
  (`Library/LastSceneManagerSetup.txt`); B5 never turn files into pointers by itself; B6 automatic
  downloads ask above 500 MB, no per-file cap for meshes; sandboxes (`Assets/DEBUG/DEV_*`) are
  treated like packs; the two editor tests (focus refresh, a prefab with a pointer mesh) run before
  building.
- **Asked with it (Max, 2026-12-05):** "the redownload interface in gitgud should have a rework. Be
  more visual, more intuitive, and easy to use". Round R18.
- **Facts the round rests on (2026-12-05):** prefabs and `.mat` are never in LFS in the four VEX
  repos; Unity 2021.3 logs one line per pointer file at import and rewrites no `.meta` / `.mat`.
- **Editor tests (2026-12-05, Unity 2021.3.39, throwaway project):** the open editor re-imports a
  file swapped under it when it regains focus (pointer ⇄ real FBX took the cube away and brought it
  back); an object whose mesh is a pointer stays in the scene with its references and draws nothing;
  `Library/LastSceneManagerSetup.txt` is rewritten on every scene open, so B4 holds.
- **Applied (2026-12-05)** (`partial_lfs.rs`: `update`, `follow_key`, `adopt`; `Session::lfs_follow_check`;
  `$lib/lfs/follow.svelte.ts`, `LfsHeadsUp.svelte`). B1 runs on every HEAD move through the tab's
  follow check (after each settled status read and on the 2-min tick), not inside checkout / merge /
  rebase themselves; a pull follows in its own run and its strip line says what came down.

## R14 · Small windows (2026-12-03)

Brief (Max): the window's minimum "remain quite big. I want it to be resizable to the size I want."
Round: `docs/lab/resize.html`.

- **Decided:** B, Reflow (Max: "I choose reflow"): the sidebar becomes a drawer below 760 px; below
  600 px a window ≥ 400 px tall stacks history over the working copy (diff opens over the lists),
  a shorter one shows one pane with a History | Changes switch. A (rails) and C (one at a time) not
  taken. The shared folding (history columns, toolbar icons then ⋯, title bar, Library chips and
  columns, the height steps) comes with it as proposed.
- **Decided:** minimum 340 × 240 (Max: "Yes"); the drawer's key `Ctrl+Shift+B` (Max: "sounds ok");
  a narrow Library drops columns as mocked.
- **Applied** (`$lib/windowFit.ts`, `RepoView`, `RepoToolbar`, `Graph`, `WorkingCopy`, `CommitBox`,
  `StatusStrip`, `TabBar` / `tabFit`, `LibraryView`), with these changes from the mock:
  - the Library's folders and smart filters open as a drawer below 640 px, not a chip row: the
    real sidebar holds a folder tree, which chips can't;
  - in a short window the strip floats over the bottom-left only while a task, a busy write or a
    notice runs, instead of a 2 px line: it keeps Cancel and the message;
  - Staged + Changes stay two lists and the notice lane stays: at 240 px both lists still get
    their 60 px, and the lane carries buttons a tooltip can't;
  - the title bar's hints also hide whenever the selected tab can't fit beside them (`fitTabs`'s
    `hidden`), not only below 560 px; the repo pill hides below 640 px (the tab names the repo).
- **Open:** the full-size views (compare, conflicts, viewers, history plan) in a narrow window.

## R16 · Title bar on very thin windows (2026-12-03)

`thintabs.html`. Brief (Max): "since the open tab never goes away, on extremely thin windows the
overflow buttons goes above the open tab."

- **Claude's pick:** A, shed then shorten: New tab (+) goes, then the selected tab's ×, then the
  chip's chevron; last, the selected tab's name ends in … (bends N2's "never truncated", only there).
- **Proposals:** B (chip and New tab merge into the selected tab as `8 ▾`), C (chip before the
  selected tab, which fades out at the edge), D (the whole row becomes one switcher tab).
- **Decided:** A, with the selected tab's name cut as the last step (Max, 2026-12-03: "go with A").
- **Applied:** `fitTabs` steps on past the fold (`TabFit.shed` 1–3, then `nameMax`, never under
  `MIN_NAME`), with the same 24 px slack back; `TabBar.svelte` closes each piece's clip (`.shed`)
  around content that keeps its width, so natural widths still measure. A drag that outruns the
  260 ms makes the closing pieces give way first, then the name ends in … for a moment; the tab's
  edge is never cut. Fixed along the way: an unfolding tab's clip now opens from 0 (it stood at the
  tab's width at once, pushing the selected tab 90 px in one frame), and the hints ease back in.

## R15 · Resize motion (2026-12-03)

`motion.html`. Brief (Max): the sidebar "collapses … kinda smoothly, but reappearing … is an instant
snap"; "smooth out all the resize transition/animation … I want smooth action". R14's thresholds stay.

- **Claude's pick:** S1 Slide (sidebar ↔ drawer), P1 Glide (inspector beside ↔ below), Q1 Slide down
  (stacked ↔ one pane, and the History | Changes switch), T1 Close up (toolbar and title bar; tucked
  buttons wipe under ⋯ like M2), C1 Close up (history and Library columns), H1 Ease (short window
  heights, the floating strip slides in and out). Shared: 260 ms, M2's easing, 24 px hysteresis on
  every threshold, motion retargets mid-flight, `prefers-reduced-motion` snaps.
- **Proposals:** S2 Wipe, S3 Fade, P2 Swing round, P3 Fade, Q2 Fade, T2 / C2 Fade then close.
- **Decided:** all of Claude's picks (Max, 2026-12-03: "go with your picks … Make sure the animations
  are super smooth, and there's no jarring or any jumps").
- **Applied:** `$lib/motion.ts` (`FOLD_MS`, the easing, `Hold` hysteresis, the `foldX` close-up
  transition), `$lib/layoutMorph.ts` + `morphOnChange.svelte.ts` (panes glide between layouts,
  re-measured each frame so a live drag doesn't jump at the end; used by `RepoView`, the Library
  drawer and the commit box), `settleLayout` in `$lib/windowFit.ts`. Toolbar, title bar, Library header
  and the commit box's hint fold with `foldX`; history and Library columns ease their grid tracks; the
  strip closes its row and floats as a pill. Deviations: the hints, brand and drawer timing follow
  260 ms too (were 180 ms); jsdom tests stub Web Animations (`$lib/test/setup.ts`).

## Title bar (2026-12-02)

Brief (Max): the custom title bar (tab strip as title bar, `decorations: false`) "looks quite good,
but I liked having gitgud's icon and name in the title bar." Round: `docs/lab/titlebar.html`.

- **Decided:** A, the brand chip: 16 px app icon + "gitgud" before the Library tab, split off by a
  hairline (Max: "I like A"). B (Library tab named gitgud), C (title row), D (command field) not taken.
- **Decided:** minimize / maximize / close line up with the rest of the bar (Max: "not aligned with
  the rest of the title bar content"): full-height hover, icon centred on the content row below the
  strip's 4 px top padding.
- **Applied:** both (`TabBar.svelte`, `WindowControls.svelte`), released in 0.5.4.

Round 2 (Max): "real windows title bar have slightly different icons sizes, like most noticeably the
X is bigger" and "center the whole text line (without breaking the tab look)".

- **Decided:** I2, Windows 11's caption metrics as SVG: 10 px dash / square (1 px rounded corners) /
  corner-to-corner X, 1 px strokes; the dash on the upper of the two centre rows, as Windows draws it
  (Max: "I2, but why is the minimize button not on the centerline (like W)").
- **Decided:** L2, everything on the bar's centre (16 of 32 px): tabs keep their shape and 4 px gap,
  each label 1 px above its tab's middle (Max: "L2, but move the tabs label 1 px down").
- **Applied:** both (`$lib/icons.ts` `minimize` / `maximize` / `restore` / `closeWindow`,
  `TabBar.svelte`, `WindowControls.svelte`), released in 0.5.5.

Round 3 (Max): "there are some issues when resizing the window to be smaller" (tabs ran over the
hints and window buttons, the hint wrapped, the window scrolled sideways).

- **Decided:** N2, overflow by width: tabs that don't fit fold into the "+N ▾" chip, whose menu lists
  them; the selected tab always shows; the fixed 8-tab cap goes. With it, tabs are **never truncated**
  (Max: "I like N2. But is shows the tabs truncated. I don't want that, because it makes them
  unreadable."): a tab keeps its full name, and folds into the chip as soon as it doesn't fit whole.
  N1 (clip), N3 (scroll), N4 (squeeze) not taken.
- **Bug fix that came with it:** brand, Library, selected tab, `+`, hints and window buttons never
  shrink or wrap.
- **Applied:** with Round 4 below.

Round 4 (Max): the Ctrl+P / Ctrl+K hints "take too much space", "Ctrl+P says what it does, but not
Ctrl+K", "I'd like for both of them to says what they do, and somehow also communicate their shortcut".

- **Decided:** H4, adaptive hint buttons: "Repos [Ctrl P]" / "Commands [Ctrl K]" (word + keycap)
  while every tab fits whole, icon + keycap (search icon / `>_`) as soon as a tab would fold into
  "+N"; the tooltip names the action and its key (Max: "I like H4, but the shortcuts are not centered
  with the text": keycaps re-centred on the label's line). H1, H2, H3 not taken.
- **Applied:** N2 + H4 (`TabBar.svelte`, `$lib/tabFit.ts`, `palette` icon), not released.

Round 5 (Max, 2026-12-03): folding is "a bit too jumpy": the tab vanishes, the chip jumps, the count
changes at once; wanted a fade, the chip sliding into place, the number rolling. Round:
`docs/lab/tabfold.html`.

- **Decided:** M2, wipe under the chip: the chip slides left over the folding tab, cut at a soft
  edge, with a small bump as it takes one (shrinks a touch as it lets one go); the "+N" count rolls
  (Max: "I like M2 the most"). M1 (fade), M3 (pocket), M4 (follow the edge) not taken.
- **Decided:** 260 ms, with the 24 px hysteresis on a resize (Max: "yes go").
- **Applied:** `TabBar.svelte`, `$lib/tabFit.ts` (`UNFOLD_SLACK`), not released.

## Vector icons instead of font glyphs (2026-12-02)

Brief (Max): "the settings icon … is a bit small and blurry", then "replace every 'icon' that is a
font glyph into real crispy vector graphics", including glyphs inside text ("Ctrl+↵ looks bad").
Rounds: `docs/lab/settings-icon.html`, `docs/lab/icons.html`.

- **Decided:** settings is the solid 8-tooth cog, 12 px (variant B, Max: "go with B").
- **Decided:** branch folders and every other folder tree (Library, Compare, LFS downloads) show an
  open / closed folder instead of the chevron (F1, Max: "go F1"); remotes keep the chevron.
- **Came with it:** one family on an 11 px grid, 1 px strokes, solid where the glyph was solid
  (`$lib/icons.ts`, `Icon.svelte`); key hints, ahead / behind arrows and the ghost rows' "⚠ conflict"
  go through `GlyphText.svelte`; cherry-pick / revert got their own commit icon (was merge's ⇄);
  worktrees became two overlapping copies so they don't read as folders.
- **Kept as text:** prose arrows, separators, value signs (∅ Δ ±), the fold label and the `?` key.

## R13 · A steady inspector (2026-12-02)

Brief (Max, 2026-12-02): "The right panel jumps too much during usage. Different sections move up and
down depending on their content. I prefer my sections and buttons stay stable and at the same spot
while working." Round: `docs/lab/stable.html` (current panel and variants A / B / C reacting to the
same actions, with a meter of how far each landmark moved).

- **Decided (2026-12-02):** B, two lists with pinned slots (Max: "go with your picks"). Changes
  above Staged (Q2); untracked files under a sub-header at the end of Changes (Q3); one permanent
  status lane above the commit box for the key hints and every notice (Q5); the commit view keeps
  the same slots, with the commit's actions where the commit box is (Q6).
- **Reversed (2026-12-02):** Staged above Changes after all (Max: "move staged above changes");
  ↑↓ walk Staged, then Changes.
- **Reversed (2026-12-02):** the commit view reserves no commit-box space (Max: "There is no need
  to show this commit section when not in Working Copy. So the inspector can take this empty space
  when checking the history"). The diff runs down to one compact row of the commit's actions; it
  still starts where the working copy's does.
- **Reversed (2026-12-02):** the commit view's file list no longer matches the working copy's two
  panes (Max: "it should be fully dragable/resizable by the user, and it can differ from the heights
  used for the details of commits in history"). Each view keeps its own splitter heights
  (`commitListsHeight`). The line between Staged and Changes trades height with Changes, so the diff
  stays put, then takes from the diff once Changes is at its 60 px floor (Max: "go (a)").
- **Not taken:** Q4, keeping a staged row faded in place until you leave the list (no pick was made).
- **Built (2026-12-02):** pane heights only from the splitters (`prefs.panes.workingChangesHeight` /
  `workingStagedHeight`, replacing `workingFilesHeight` / `commitFilesHeight`); headers always drawn;
  multi-select actions in the pane header; overlap / LFS lock / .meta notices in `StatusLane`
  (first one shown, "+N" for the rest); commit options as a popover; the commit view's lists as tall
  as the two panes, so its diff starts at the same height. `e2e/steady.test.ts` checks it.

## Open in Explorer, terminal and editor (2026-11-26)

No lab round: menu entries, decided in chat. Brief (Max): "Open in Explorer & terminal next", from
the gap list against other clients.

- **Decided (2026-11-26):** the terminal is a setting, default Windows Terminal (its default
  profile), PowerShell when `wt` isn't installed (Max: "Setting, default WT"). "Open in editor" is in
  too, a setting with VS Code as default (Max: "Yes, setting, VS Code default"). Entries go on repos
  (Library row, repo tab, Ctrl+K) and on a new right-click menu for file rows (working copy, commit,
  compare) (Max: "Repo (Library, tab, Ctrl+K), File rows (new right-click)"). Not on sidebar
  branches.
- **Claude's picks while building (2026-11-27):** Git Bash and Command Prompt are also in the
  terminal list; editors are VS Code, Rider, Visual Studio or any program (given the file, or the repo
  folder). VS Code opens the repo folder at the file (`-g`); Visual Studio opens the file alone
  (`/Edit`). "Copy path" joined the file menus. The repo tab got a right-click menu (it had none)
  with "Close tab". A deleted file's editor entry is disabled.
- **Built (2026-11-27):** all of it; not yet tried by hand in the real app (the tests never start a
  window).

## R12 · Compare any two (2026-11-26)

Brief (Max, 2026-11-26): "Compare any two", picked from the gap list against Fork, Sourcetree,
GitKraken and Tower. Round: `docs/lab/compare.html`, built on pairs measured in the VEX repos
(35 to 73,162 files; escape1's Dev_Sam: 23 files as snapshots, 0 as "what it brings").

- **Decided (2026-11-26):** **B, a compare view of its own.** Max: "B Compare view". Two pickers
  (branch, tag, commit, working copy, stash), the mode, Swap; commits only on each side, files by
  folder with a kind summary, the existing viewers. A's Ctrl+click and "Compare with current" open it
  (Claude's pick, came with B).
- **Rejected for now:** A as the whole feature (kept as a way in), C (pin a base), D (branch card).
- **Decided (2026-11-26, Max: "Go" on Claude's picks):** two branches open in "What B brings"
  (question 2); "Take B's version of this file", undoable, is in, cherry-pick from the view later
  (question 3); the merge prediction shows when B is a branch (question 4).
- **Claude's picks while building (2026-11-26):** a tag's "Compare with current" puts the tag on the A
  side (so B shows what changed since that build); a branch's puts the current branch on A. A commit
  row offers "Compare with <current>" (the commit as A) and "Compare with working copy". Ctrl+K opens
  the current branch against its upstream (else the working copy). The picker finds branches, tags,
  stashes and the working copy by name, and takes a typed hash; searching commits by subject isn't in.
- **Built (2026-11-26):** core compare + file / Unity diffs + take version, the view, the pickers, the
  four ways in.
- **Not built:** commit search by subject in the picker; clicking a listed commit; cherry-pick from the
  view (question 3: later); an empty state for 0 files in snapshot mode beyond "0 files".

## R11 · Overlap radar (2026-11-26)

Brief (Max, 2026-11-26): "1 Overlap radar", picked from an analysis of the VEX repos (14 people on
one shared branch; 71 of 477 merges in 90 days joined two sides that changed the same file, 59 of
those 134 files in LFS). Round: `docs/lab/overlap.html`.

- **Decided (2026-11-26):** **B, heads-up when it starts.** Max: "B Heads-up". A's marks on working
  copy rows, the strip and the commit box, plus one interruption (a toast in gitgud, a Windows
  notification when it's in the background) when a file you're changing and origin's changes meet,
  only for files git can't merge as text.
- **Rejected for now:** C (team board) and D (soft claims, useless until the team runs gitgud). Not
  ruled out as later additions.
- **Decided (2026-11-26):** the active tab fetches every **2 minutes** (question 3, Max: "q3: 2
  minutes"); Windows notifications are **a setting, on by default** (question 5, Max: "it should be
  a setting, default ON"). Questions 2 (compare with the main branch too) and 4 (interrupt only for
  won't-merge files) taken as Claude's picks (Max: "GO").
- **Claude's picks while building (2026-11-26):** when a won't-merge file has uncommitted edits, the
  heads-up offers "Commit, then pull" instead of "Pull now": git refuses to pull over an uncommitted
  file the incoming change touches, and the conflict view needs a real merge (a stash pop's conflicts
  don't open it). The button focuses the commit box; the next commit runs the pull. The toast sits over
  the bottom of the history, clear of the commit box. Only the active tab fetches every 2 min; other
  tabs don't fetch in the background (as before), but their radar re-reads on every outside change.
- **Built (2026-11-26):** core `overlap` + command, row marks, strip count, commit-box line, heads-up
  toast, Windows notification with its Settings switch, 2-min fetch for the active tab.
- **Not built:** the mark on your unpushed commit's graph row (state 4 on the page); "Unity is open,
  save the scene first" hint in the toast; told heads-ups are forgotten on restart (one repeat per
  overlap after a relaunch).

## R10 · Partial LFS download (2026-11-26)

Brief (Max, 2026-11-26): "Let's start on partial lfs" (spec Q7, brought forward from "later").
Round: `docs/lab/lfs.html`, built on sizes measured in the VEX repos.

- **Decided (2026-11-26):** **B, what your scenes use.** Max: "B". Downloads what the chosen scenes
  reference through GUIDs (default: Build Settings' scenes) plus what Unity always loads; A's folder
  tree stays inside B as an override tab (Claude's pick, came with B).
- **Max's question (2026-11-26):** "what when I need to get one of the ommited files later?" Answered
  in the round's "Getting a skipped file later" section.
- **Decided (2026-11-26):** keep what you download (question 6). Max: "Yes". Every download joins
  the list under "Kept by you" until removed.
- **Claude's picks, applied while Max was away (2026-11-26, Max: "Don't ask anything, just work"):**
  the clone dialog's "LFS: download only what the build's scenes use" is on by default (question 2);
  applying turns no-longer-needed files back into pointers, only unmodified ones whose object stays in
  `.git/lfs`, refused while Unity has the project open (question 3); the dialog opens from Ctrl+K ›
  "LFS downloads" (question 4: not yet from the Library's right-click or the strip).
- **Built (2026-11-26):** the dialog (scenes, kept, always kept, skipped folders with Download,
  Download everything), the plan / apply / download backend, the clone option.
- **Not built / open:** reading Unity's `Editor.log` for skipped files Unity asked for; the Library's
  LFS column and the pull summary; ☁ marks on file rows. The Unity pointer-file test (question 5) has
  not been run: nobody has opened a partial project in Unity yet.
- **Decided (2026-12-05):** a pull follows the scenes. Max: "The first scenario (sam adds
  something) seems easy and logical. So let's add that". The file list was frozen at apply, so a
  teammate's new file from a skipped pack came down as a pointer. Built: after a pull, re-plan and
  download what the followed scenes now use; add-only (never turns files into pointers).
- **Open (2026-12-05):** getting a skipped prop you want yourself. Max on a Unity-side Download
  button: "a bit out of scope from a git client … This needs more reflexion". Round R17,
  `docs/lab/skipped.html`.

## R9 · Merge by property (2026-11-26)

Brief (Max, 2026-11-26): "if I push one field change in a scriptable object, and Miguel push another
change of another property in the same file, I'm gonna get a merge conflict because it's considered
binary data, instead of a clean merge because the 2 properties were independant" … "a big .unity file
is on LFS, but it's basically a yaml with properties we can edit?" … "the merge shouldn't be
automatic. You get a conflict as "normal", and an option to merge inteligently (with clear feedback
of the changes and merged result)". Round: `docs/lab/merge.html`.

- **Decided (2026-11-26):** M2 and every Claude's pick. Max: "go with your picks". That is:
  1. **M2:** R4-A's property table extended to every change: clashes on top (unpicked), one-sided
     changes below, filters All / Clashes / Yours / Theirs / Objects added-deleted, 1 / 2 / E per
     row, merged result in 3D on the right with the Changes tint by source.
  2. **One-sided changes come in applied**, each can be flipped; only clashes block saving.
  3. **Both sides added children under one parent: ask** for the order (a clash row).
  4. **Counts are computed when the conflict opens**, in the background (the E offer).
  5. **Also offered for Unity YAML not in LFS** (when Smart Merge isn't set up or gives up).
- **Came with it, not discussed separately:** never automatic, the file stops as a normal conflict
  and the offer sits in the pick-a-side view; objects matched by fileID, reference lists by ID, value
  lists by position only when one side changed them; deleted-vs-edited is an object-level clash; save
  writes the YAML and stages it (LFS clean filter), then the post-merge check; every pick and the save
  undoable; same view in rebase and cherry-pick stops; a missing LFS side offers Fetch; a
  binary-serialized side gets a reason instead of the offer.
- **Built (2026-11-26):** all of it except the 3D result pane.
  The R4-A table's "Pick all" buttons stay, for clashes only.
- **Decided (2026-11-26):** the 3D result pane is **A, on demand**. Max: "Go A". Built from the
  current picks when the pane opens or on Rebuild (R); later picks mark it out of date ("Out of date ·
  N picks since"), never rebuild by themselves. Not chosen: B Live, C No result pane.
- **Built (2026-11-26):** A, 3D only (Max: "Go, 3D only"; the mock's Structure | 3D switch left out).
  "Result in 3D" in the table's header opens the pane, for `.unity` and `.prefab` files. The result
  shows Changes-shaded by source; Textured is one click away. Claude's call: objects are matched to
  rows by their object path, so a repeated sibling name tints only the first.

## R8 · App stats in the strip (2026-11-26)

Brief (Max, 2026-11-25): "I'm not sure the little git version and path in the bottom right corner is
useful. What would be more useful is some app stats, like cpu, ram, and cache usage (in each repo)
don't make it boring, like not just CPU: 2%. but must remain 100% clear and readable. The cache stat
can be clicked to show a little context window with a clear button". Round: `docs/lab/stats.html`.

- **Decided (2026-11-26):** S1 Trace and C1 cache popover, with every Claude's pick. Max: "S1 Trace
  + my picks". That is:
  1. **S1 Trace:** CPU as a 40-second trace (amber above 50%, orange above 85%) then the exact %;
     RAM and cache as plain numbers with short labels; the cache stat is a button with a drum icon.
  2. **CPU scale:** a share of the whole machine, like Task Manager.
  3. **RAM:** the whole process tree, WebView2 included; hover splits app / view / git.
  4. **Library tab:** the cache stat shows every repo's caches together; the popover lists the
     biggest repos, each with its own Clear, plus Clear all.
  5. **Clear** also drops the viewers' in-memory model cache.
- **Came with it, not discussed separately:** the git version and path leave the strip (Settings ›
  Git has them); sampled every 2 s, paused while the window is hidden (R23 changed this); Clear never touches LFS
  objects or git's commit-graph, and has no confirm since everything it removes rebuilds.
- **Built (2026-11-26):** as decided. The popover's "Settings › Caches" link opens Settings (at the
  top) and reads "More in Settings"; the Library tab's popover has no such link.

## R7 · Previews for more file types (2026-11-24)

Brief (Max, 2026-11-24): "Would be awesome if we can preview/compare: images pdfs sounds textures
mats and many more game dev or dev file formats". Images and textures already exist (image diff,
texture viewer); `.svg` already opens in the image diff.

- **Decided:** one batch with every format offered. Max picked "Unity .mat, Audio, PDF, Fonts + SVG
  + video" and "Sprite atlases/slices, Animation curves, Data tables, Unity scenes 3D".
- An adversarial review ran before the round was shown; its fixes are in the page (SVG marked as
  existing, `.spriteatlas` split from sprite sheets, no spinning ball or drifting scene camera per
  R6's "Never", `.mat` / `.anim` / ScriptableObject storage costs, AIFF and codec limits, counts
  corrected, new states: `.meta`-only change, binary Unity asset, conflict side picker).
- **Decided:** every Claude's pick on `docs/lab/viewers.html`. Max: "Go with your picks". That is:
  1. **Shared frame as a rule:** the header holds only how the two versions are arranged (Side by
     side / Swipe / Onion; Stacked / Overlay for sound); every other view switch lives in the pill
     over the view; Expand on the right. Frames that broke this get redrawn when built.
  2. **Defaults:** M1 Ball + changes, A1 Stacked lanes + A/B, P1 Pages + changed-page rail, T1
     Specimen + glyph grid, S1 as today (plus an attribute caption and Source), V1 Synced players,
     SP1 Slices over the texture, AC1 Curve editor, D1 Grid with cell diff, U1 R6 Studio +
     hierarchy. The other variants come later as modes, one at a time (A2 → Overlay, P2 → Text,
     T2 → Onion, AC2 → Dope sheet, D2 → nested cells, V2 → scrub preview, U2 → Map).
  3. **Unity text files** (.mat, .anim, .asset, .unity): R6's "Structure | 3D" grows to
     **Visual | Structure | Source**, opening in Visual, remembered per format.
  4. **Audio and video:** never autoplay, video starts muted, one app-wide volume.
  5. **Remembered choices** (A/B, Stacked/Overlay, PDF Text, Changed rows, Curves/Dope sheet…):
     per format.
  6. **New dependencies:** pdf.js (frontend); a Rust font parser (`ttf-parser` or `skrifa`, plus
     WOFF2 decompression); `symphonia` (Rust audio decoding: AIFF, true rate, loudness,
     spectrogram); a Rust MP4/MOV container parser for fps and codec. No ffmpeg / ffprobe.
  7. **A `.meta`-only change** opens the asset's viewer with an "import settings changed" note.
  8. **"Your mesh" (.mat) and "3D" (.anim):** a reverse lookup offers a list of users, first one
     preselected.
  9. **TextMeshPro font assets:** later; the .otf / .ttf viewer first.
  10. **Scenes:** a merged Changes view as an extra mode next to side by side; a scene opens in
      Structure first above 20k objects (a guess, to measure).
  11. **Auto-download:** the 25 MiB LFS rule holds for audio and video; "Open in default app"
      writes the old version to the OS temp folder, deleted when gitgud closes.
  12. **Build order:** fonts, .mat, audio, data tables, PDF, video, sprite sheets, curves, scenes.
      SVG already works.
- **Came with the picks, not discussed separately:** `.spriteatlas` changes show as a packables
  table (the packed page lives in `Library/`); a `.asset` picks its viewer by its first object
  (ScriptableObject → grid, Mesh → 3D, TMP font → later, else Structure); binary Unity assets get a
  "binary format" card pointing to the Force Text check; all viewers work in the conflict side
  picker with sides named Yours / Theirs (Parent / Commit in a commit).
- **Not applied yet:** nothing is built. The frames on the page that break rule 1 (A1, AC1, D1, P1,
  M1 / SP1 pill position, U1) aren't redrawn.
- **Decided (2026-11-24):** in the 3D Changes shading, everything under a modified object (a moved
  GameObject's mesh child) is tinted amber too; before, only the object itself counted and its mesh
  stayed grey. Max: "Yes, tint it".

## R6 · 3D preview (2026-11-23)

Brief (Max, 2026-11-23): "a 3D preview of prefabs, fbx, meshes, with texture et al if applicable".
Before the round: three.js renders it ("A. Three J's"); animations are in scope ("B. Yes, and
animations"); three compare modes, side by side, onion skin and swipe ("C. Yes, plus de slider (so
side, onionskin and slider)").

- **Decided:** **R6-A Studio**, plus D's change tint as a toggle. Max: "Studio! But with the added
  option to toggle the textures in the side by side with the change tint". The shading toggle is
  Textured / Changes (clay tinted green added, red removed, amber modified).
- **Decided:** the shading an asset opens in **remembers the last choice**. Max picked "Remember last
  choice" (Claude's pick was Changes for changed files).
- **Decided:** in Changes mode **D's legend shows** (each change with why, click flies to it); hidden
  in Textured. Max picked "Yes, in Changes mode".
- **Decided:** animation on open **remembers the last choice** (playing or paused). Max picked
  "Remember last choice" (Claude's pick was paused). Both versions always run the same clip at the
  same time.
- **Decided:** the backdrop **follows the app theme**, not A's fixed studio grey. Max picked "Follow
  app theme".
- **Decided:** **no turntable**. Max picked "Never".
- **Decided:** camera: left-drag orbit, right-drag pan, wheel zoom, F frames, double-click frames what
  you hit. Max picked "Simple + F".
- **Decided:** **inline where the image diff is, plus Expand** to fill the window. Max picked "Inline +
  Expand".
- **Not chosen:** R6-B Inspector panel, R6-C Light table, R6-D Change tint as the whole look (its tint
  and legend live on inside A). No reason given.
- **Came with A, not discussed separately:** controls in a floating pill top-right (shading, Wire);
  video-player transport along the bottom (play, clip picker, scrub, time); stats chip above it
  (tris, verts, meshes, materials, textures, with deltas); real key-light shadow on an invisible
  floor; faint grid; the four states drawn on D (new file, missing references in magenta, LFS not
  downloaded, approximated shader note) carry over to A.
- **Applied 2026-11-23:** built as `ModelViewer` (see CLAUDE.md "3D models"); the decided combination
  is drawn as "R6 · As decided" on `docs/lab/viewer3d.html`. Not built: viewing a `.asset` Mesh file on
  its own (it still opens as Unity YAML; prefabs that use one draw it), trimming FBX clips to a
  `clipAnimations` frame range (the whole take plays), and OBJ `.mtl` materials.
- **Decided 2026-11-23** (build plan):
  - A prefab change opens **in 3D first**, with a Structure | 3D switch in its diff header that then
    remembers the last choice. Max picked "Switch, 3D first".
  - GUIDs in old versions resolve through the **working copy's index, falling back to the `.meta`
    files at that commit**. Max picked "Current + fallback".
  - **All three phases ship together**: standalone models (FBX / OBJ / glTF / GLB), Unity prefabs
    (materials, nested prefabs, variants), and `.asset` meshes, Animator / `.anim` clips, the
    big-mesh warning. Max picked "All three phases".
  - A standalone FBX **honours its `.meta` material remapping** (`externalObjects`), falling back to
    embedded / relative textures. Max picked "Honour .meta remaps".

## R4 · Merge conflicts, Unity first (2026-11-21)

- **Decided:** **R4-A Property table**. Max: "A, as picked". A Unity YAML conflict opens as one row
  per changed property (object › component › property; base / yours / theirs / result; 1 / 2 / E to
  pick); fileIDs resolved to names; raw YAML one tab away.
- **Decided:** Smart Merge (UnityYAMLMerge driver) is **offered at the first merge** that hits Unity
  files, not set up on open. Max picked "Offer at first merge".
- **Decided:** what Smart Merge merged on its own is **listed, collapsed** under the real conflicts.
  Max picked "Listed, collapsed".
- **Decided:** "merged, verify" flags **block Commit merge until each is confirmed**. Max picked "Block
  until confirmed".
- **Decided:** code conflicts use **three columns**, yours | result | theirs, arrow per hunk. Max picked
  "Three columns".
- **Not chosen:** R4-B Annotated text (for Unity files), R4-C Two hierarchies, R4-D One at a time. No
  reason given.
- **Came with A, not discussed separately:**
  - the conflict list on the left, grouped by kind (Unity YAML, code, LFS binary), files staged as
    they're resolved, Ctrl+Z undoes a pick;
  - the merge banner keeps Commit merge disabled until every file is resolved, Abort always there;
  - after every automatic Smart Merge, gitgud compares both sides per property and raises "merged,
    verify" where both changed the same one (the spike's S5);
  - LFS binaries: pick a side using the image diff, with lock info;
  - setup writes only `.git/config` and `.git/info/attributes`, driver with `--force`; "Resolve as text
    this time" and "Other Unity version…" offered;
  - after resolving: a summary (picked / verified / auto-merged), a post-merge check (prefabs re-read,
    no missing references, no duplicate fileIDs), prefilled merge message, Ctrl+Z undoes the merge.
- **Not applied yet:** the YAML tab and "Open in Unity" aren't drawn in detail; no spec.

## R3 · Many projects (2026-11-21)

Brief (Max, 2026-11-21): "a lot of them", "ideally folders or categories"; 150+ repos; several open at
once as tabs.

- **Decided:** **R3-A Library tab + folders**. Max: "A, as picked". The first tab is always the Library:
  every repo with branch, changes, ahead/behind, locks held, last activity, host; folders on the left,
  smart filters below them; type to filter, Enter opens in a new tab.
- **Decided:** **one folder per repo**, no tags. Max picked "One folder per repo".
- **Decided:** folders **nest freely**, drag to rearrange. Max picked "Nest freely".
- **Decided:** Library status is **local only, no background fetch**; "behind" shows the last known
  value with its age, plus a manual "Fetch all visible". Max picked "Local only, no auto-fetch".
- **Decided:** **reopen last session's tabs** on launch, Library first. Max picked "Reopen last
  session's tabs".
- **Not chosen:** R3-B Project rail, R3-C Switcher + tags, R3-D Smart groups only. No reason given.
- **Came with A, not discussed separately:**
  - open repos are tabs (Ctrl+Tab, Ctrl+W), dot for uncommitted work, lock icon for locks held,
    overflow menu when they don't fit;
  - Ctrl+P "go to repo" from anywhere; an already-open repo jumps to its tab;
  - status cached and refreshed only for visible rows (no 150× `git status` at startup);
  - smart filters: Uncommitted, Not pushed, Locks I hold, Unity projects, Missing on disk;
  - inside a folder, each subfolder lists its most recent repos first with "show all";
  - "Scan a folder" adds many repos at once and suggests folders from the disk layout; known repos skipped;
  - a repo missing on disk stays in place, greyed, with Locate… / Remove from gitgud.
- **Not applied yet:** the "Fetch all visible" button and "behind (2 h ago)" age aren't drawn; no spec.

## R2 · History edits (2026-11-21)

- **Decided:** **R2-A Plan beside preview**. Max: "A, as picked". "Edit history" turns the inspector
  into the rebase plan (action per commit with single-key P/R/E/S/F/D, drag or Alt+↑↓ to move,
  conflict prediction per step); the graph draws the result as dashed "after" rows over the faded
  current commits; nothing runs until Start.
- **Decided:** `fixup!` / `squash!` commits are **applied automatically** when the plan opens. Max
  picked "Apply automatically".
- **Decided:** plan order is **newest first**, matching the graph. Max picked "Newest first".
- **Decided:** after rewriting a pushed branch, the Done panel **offers "Force-push with lease" right
  away**. Max picked "Offer it right away".
- **Decided:** **single-commit edits apply at once** (reword the tip inline with R, F/D on one commit),
  undone with Ctrl+Z; anything touching 2+ commits or older history opens the plan. Max picked "Apply
  at once, undo with Ctrl+Z".
- **Not chosen:** R2-B Edit in place (as the whole model; its instant edits survive only for the
  single-commit case above), R2-C Plan dialog, R2-D Now | After. No reason given.
- **Came with A, not discussed separately:**
  - a neutral "Planning … nothing changes until Start" banner while the plan is open;
  - the plan footer states the result ("3 commits → 2", "final files identical to now", conflicts
    predicted) and warns when the branch is on origin;
  - a predicted conflict names the step, commit and file, and offers "Show the conflict" / "Keep the
    old base" before "Start anyway";
  - Squash opens the combined message inline in the plan; Fixup drops the folded commit's message;
  - "Update dependent branches" checkbox (`--update-refs`) in the plan;
  - after Done, the old remote commits stay drawn faded under `origin/<branch>`; no "update from
    remote" button.
- **Not applied yet:** the instant single-commit edits aren't drawn; the 3-way / Smart Merge resolver
  is round 3; no spec.
- **Decided 2026-11-22** (while building, screens the mocks don't draw; Max picked Claude's pick each time):
  - "Edit history" opens from a commit row: Shift+E or right-click → "Edit history from here"; the plan
    covers that commit up to HEAD, onto its parent; the Onto chip lists local branches. Max picked
    "Commit row: Shift+E + menu".
  - An Edit (E) stop keeps the graph and working copy; the R1 state 1 banner reads "Stopped at step n
    of m to edit …" with Continue (amends what is staged) / Abort. Max picked "Banner + normal layout".
  - "Show the conflict" shows the predicted file with git's conflict markers in the plan's diff area,
    yours / theirs tinted, read-only. Max picked "File in the plan's diff area".
  - History with merge commits in the range, and the root commit, are refused in v1 with a plain
    message. Max picked "Refuse for now".

## R1 · Main window layout (2026-11-21)

- **Decided:** layout **R1-A Graph centre**. Max: "A, as picked". Sidebar | graph | inspector; the
  top "uncommitted" row turns the inspector into staging, a commit row into that commit's diff.
- **Decided:** graph rows **24 px by default, with one app-wide Compact/Standard toggle (20 px in
  Compact)**. Max picked "24 px default + compact toggle".
- **Decided:** on an ultrawide (above ~2400 px) **the inspector splits in two**: file lists and commit
  box | diff. Sidebar and graph unchanged. Max picked "Inspector splits in two".
- **Not chosen:** R1-B Stage desk, R1-C One timeline, R1-D Tiles. No reason given; don't re-propose as
  whole layouts. Parts may come back only if Max asks.
- **Came with A, not discussed separately** (treat as decided-by-implication; raise if they cause
  trouble):
  - the op log is its own panel (sidebar entry, Ctrl+3), not woven into history (R1 Q2);
  - locks and agent proposals are permanent sidebar sections (R1 Q3);
  - the toolbar's Undo button names the last action; Ctrl+K palette field in the toolbar;
  - in-progress operations (rebase, merge) take a banner above all panes with Continue / Skip / Abort;
  - conflicts listed by kind (code, Unity YAML, LFS binary) with a resolver each;
  - the six states drawn on A (round 1 page) are the reference for those screens.
- **Not applied yet:** `docs/spec.md` doesn't exist; the ultrawide split and the Compact density aren't
  drawn on the lab page.
