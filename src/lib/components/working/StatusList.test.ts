import { fireEvent, render as renderComponent, screen, within } from "@testing-library/svelte";
import type { ComponentProps } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { describe, expect, it, vi, type Mock } from "vitest";
import type { Entry, Status } from "$lib/api";
import { parseFilter } from "$lib/changes/filter";
import { NO_STATS, paneLists, type PaneOptions } from "$lib/changes/rows";
import { mockCommands } from "$lib/test/ipc";
import { fakeRepoTab, type FakeTabParts } from "$lib/test/repoTab.svelte";
import StatusList from "./StatusList.svelte";

const status = (entries: Entry[], head: Status["head"] = { kind: "branch", name: "main" }): Status => ({
  root: "C:/work/repo",
  head,
  entries,
});

/** What the tab around the lists holds, and does. */
interface Tab {
  status: Status;
  busy?: boolean;
  stats?: PaneOptions["stats"];
  pending?: Map<string, { staged: boolean }>;
  locksSupported?: boolean;
  onstage?: Mock;
  onunstage?: Mock;
  ondiscard?: Mock;
  onlock?: Mock;
  fileActions?: Record<"history" | "blame" | "compareHead" | "stash" | "ignore", Mock>;
}
type Props = Tab & Omit<ComponentProps<typeof StatusList>, "lists"> & Partial<Pick<PaneOptions, "view" | "folds">>;

function split({ view = "list", folds = new Map(), ...given }: Props) {
  const { status, busy = false, stats = NO_STATS, pending = new Map(), locksSupported = false, onstage, onunstage, ondiscard, onlock, fileActions, ...own } = given;
  const { pane = "changes", query = parseFilter(""), exts = new Set() } = own;
  const parts: FakeTabParts = {
    session: { status, root: status.root, busy },
    extras: { stats, locksSupported },
    actions: { pending: new SvelteMap(pending), stage: onstage ?? vi.fn(), unstage: onunstage ?? vi.fn(), discard: ondiscard ?? vi.fn(), lockFile: onlock ?? vi.fn() },
    nav: {
      openFileHistory: fileActions?.history ?? vi.fn(),
      openFileBlame: fileActions?.blame ?? vi.fn(),
      compareWithHead: fileActions?.compareHead ?? vi.fn(),
      openStashFiles: fileActions?.stash ?? vi.fn(),
      openIgnore: fileActions?.ignore ?? vi.fn(),
    },
  };
  return { parts, props: { ...own, lists: paneLists(status, pane, { view, query, exts, stats, folds, foldMeta: true }) } };
}

function renderList(given: Props) {
  const { parts, props } = split(given);
  return renderComponent(StatusList, { props, context: fakeRepoTab(parts).context });
}

/** Both panes, as the working copy draws them. */
function both(props: Omit<Props, "pane">) {
  renderList({ ...props, pane: "changes" });
  renderList({ ...props, pane: "staged" });
}

function render(props: { status: Status; busy?: boolean }) {
  const onstage = vi.fn();
  const onunstage = vi.fn();
  both({ ...props, onstage, onunstage });
  return { onstage, onunstage };
}

/** Each row as badge + path, e.g. "Mboth.txt". */
const rows = (group: string) =>
  within(screen.getByRole("list", { name: group }))
    .getAllByRole("listitem")
    .map((li) => li.querySelector(".badge")!.textContent! + li.querySelector(".path")!.textContent!);

const pane = (name: "Changes" | "Staged") => screen.getByRole("region", { name });

const ENTRIES: Entry[] = [
  { path: "both.txt", kind: "tracked", index: "modified", worktree: "modified" },
  { path: "conflict.txt", kind: "conflicted", index: null, worktree: null },
  { path: "gone.txt", kind: "tracked", index: null, worktree: "deleted" },
  { path: "new.txt", kind: "tracked", index: "added", worktree: null },
  { path: "odd.txt", kind: "tracked", index: "typeChange", worktree: null },
  { path: "stray.txt", kind: "untracked", index: null, worktree: null },
];

describe("StatusList", () => {
  it("puts changes, untracked files and conflicts in the Changes pane, staged files in the Staged pane", () => {
    render({ status: status(ENTRIES) });

    expect(rows("Changes")).toEqual(["Mboth.txt", "Dgone.txt"]);
    expect(rows("Untracked")).toEqual(["?stray.txt"]);
    expect(rows("Conflicts")).toEqual(["!conflict.txt"]);
    expect(within(pane("Changes")).getAllByRole("list").map((l) => l.getAttribute("aria-label"))).toEqual([
      "Changes",
      "Untracked",
      "Conflicts",
    ]);
    expect(rows("Staged")).toEqual(["Mboth.txt", "Anew.txt", "Todd.txt"]);
  });

  it("always draws both pane headers, with a line where a pane is empty", () => {
    render({ status: status([{ path: "a", kind: "untracked", index: null, worktree: null }]) });

    expect(screen.getByRole("heading", { name: "Changes 0" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Staged 0" })).toBeInTheDocument();
    expect(within(pane("Staged")).getByText("Nothing staged · Space stages the selected file")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Stage all (Changes)" }), "nothing for it to stage").not.toBeInTheDocument();
  });
});

describe("StatusList actions", () => {
  it("stages a changed or untracked file and unstages a staged one", async () => {
    const { onstage, onunstage } = render({ status: status(ENTRIES) });

    await fireEvent.click(screen.getByRole("button", { name: "Stage gone.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Stage stray.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Unstage new.txt" }));

    expect(onstage.mock.calls).toEqual([[["gone.txt"]], [["stray.txt"]]]);
    expect(onunstage.mock.calls).toEqual([[["new.txt"]]]);
  });

  it("marks a conflict resolved by staging it", async () => {
    const { onstage } = render({ status: status(ENTRIES) });

    await fireEvent.click(screen.getByRole("button", { name: "Mark resolved conflict.txt" }));

    expect(onstage).toHaveBeenCalledWith(["conflict.txt"]);
  });

  it("stages or unstages a whole group", async () => {
    const { onstage, onunstage } = render({ status: status(ENTRIES) });

    await fireEvent.click(screen.getByRole("button", { name: "Stage all (Changes)" }));
    await fireEvent.click(screen.getByRole("button", { name: "Stage all (Untracked)" }));
    await fireEvent.click(screen.getByRole("button", { name: "Unstage all (Staged)" }));

    expect(onstage.mock.calls).toEqual([[["both.txt", "gone.txt"]], [["stray.txt"]]]);
    expect(onunstage.mock.calls).toEqual([[["both.txt", "new.txt", "odd.txt"]]]);
  });

  it("discards every change only on a second click within 3 s", async () => {
    vi.useFakeTimers();
    try {
      const ondiscard = vi.fn();
      both({ status: status(ENTRIES), onstage: vi.fn(), onunstage: vi.fn(), ondiscard });

      await fireEvent.click(screen.getByRole("button", { name: "Discard all (Changes)" }));
      expect(ondiscard, "the first click only arms it").not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: "Confirm discard all (Changes)" })).toHaveTextContent("Discard 2?");

      await vi.advanceTimersByTimeAsync(3000);
      await fireEvent.click(screen.getByRole("button", { name: "Discard all (Changes)" }));
      expect(ondiscard, "disarmed after 3 s").not.toHaveBeenCalled();

      await fireEvent.click(screen.getByRole("button", { name: "Confirm discard all (Changes)" }));
      expect(ondiscard.mock.calls).toEqual([[["both.txt", "gone.txt"]]]);
      expect(screen.queryByRole("button", { name: "Discard all (Staged)" }), "never on the Staged pane").toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("offers no bulk action for conflicts", () => {
    render({ status: status(ENTRIES) });

    expect(screen.queryByRole("button", { name: /all \(Conflicts\)/ })).not.toBeInTheDocument();
  });

  it("opens a file's diff on the side it was clicked", async () => {
    const onselectfile = vi.fn();
    both({ status: status(ENTRIES), onstage: vi.fn(), onunstage: vi.fn(), onselectfile });
    const button = (group: string, path: string) =>
      within(screen.getByRole("list", { name: group })).getByRole("button", { name: path });

    await fireEvent.click(button("Staged", "both.txt"));
    await fireEvent.click(button("Changes", "both.txt"));
    await fireEvent.click(button("Untracked", "stray.txt"));

    expect(onselectfile.mock.calls).toEqual([
      ["both.txt", "staged"],
      ["both.txt", "unstaged"],
      ["stray.txt", "unstaged"],
    ]);
    expect(within(screen.getByRole("list", { name: "Conflicts" })).queryByRole("button", { name: "conflict.txt" })).toBeNull();
  });

  it("offers Discard on unstaged and untracked files only", async () => {
    const ondiscard = vi.fn();
    both({ status: status(ENTRIES), onstage: vi.fn(), onunstage: vi.fn(), ondiscard });

    await fireEvent.click(screen.getByRole("button", { name: "Discard gone.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Discard stray.txt" }));

    expect(ondiscard.mock.calls).toEqual([[["gone.txt"]], [["stray.txt"]]]);
    expect(within(screen.getByRole("list", { name: "Staged" })).queryByRole("button", { name: /^Discard/ })).toBeNull();
    expect(within(screen.getByRole("list", { name: "Conflicts" })).queryByRole("button", { name: /^Discard/ })).toBeNull();
  });

  it("marks the shown file on its side only", () => {
    both({
      status: status(ENTRIES),
      selected: { path: "both.txt", side: "unstaged" },
      onstage: vi.fn(),
      onunstage: vi.fn(),
      onselectfile: vi.fn(),
    });

    const pressed = screen.getAllByRole("button", { pressed: true });
    expect(pressed).toHaveLength(1);
    expect(within(screen.getByRole("list", { name: "Changes" })).getByRole("button", { name: "both.txt" })).toBe(pressed[0]);
  });

  it("keeps stage and unstage live while busy, each click queued, and holds every other action", () => {
    render({ status: status(ENTRIES), busy: true });

    const live = /^(Stage|Unstage) /;
    for (const button of screen.getAllByRole("button").filter((b) => !b.matches("[data-file-row]"))) {
      const name = button.getAttribute("aria-label") ?? button.textContent!;
      if (live.test(name)) {
        expect(button, name).toBeEnabled();
      } else {
        expect(button, name).toBeDisabled();
      }
    }
    expect(screen.getByRole("button", { name: "Stage stray.txt" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Mark resolved conflict.txt" })).toBeDisabled();
  });

  it("marks the rows of files whose stage or unstage is on its way", () => {
    both({ status: status(ENTRIES), pending: new Map([["stray.txt", { staged: true }]]), onstage: vi.fn(), onunstage: vi.fn() });

    const row = (name: string) => screen.getByRole("button", { name }).closest("li")!;
    expect(row("Stage stray.txt")).toHaveClass("pend");
    expect(row("Stage gone.txt")).not.toHaveClass("pend");
  });

  it("puts the selection's Stage / Discard / Clear in its pane's header and forwards Shift/Ctrl mods", async () => {
    const onstage = vi.fn();
    const ondiscard = vi.fn();
    const onselectfile = vi.fn();
    const onclearselection = vi.fn();
    const selectedKeys = new Set(["unstaged:both.txt", "unstaged:stray.txt"]);

    both({
      status: status(ENTRIES),
      selected: { path: "stray.txt", side: "unstaged" },
      selectedKeys,
      onstage,
      onunstage: vi.fn(),
      ondiscard,
      onselectfile,
      onclearselection,
    });

    const acts = screen.getByRole("group", { name: "Selected files" });
    expect(acts.closest("h2")).toHaveTextContent(/^Changes 2/);
    expect(screen.queryByRole("button", { name: "Stage all (Changes)" }), "the selection's actions take its place").toBeNull();
    expect(screen.getAllByRole("group", { name: "Selected files" }), "not on the Staged pane").toHaveLength(1);

    await fireEvent.click(within(acts).getByRole("button", { name: "Stage 2" }));
    expect(onstage).toHaveBeenCalledWith(["both.txt", "stray.txt"]);

    await fireEvent.click(within(acts).getByRole("button", { name: "Discard 2" }));
    expect(ondiscard).toHaveBeenCalledWith(["both.txt", "stray.txt"]);

    await fireEvent.click(within(acts).getByRole("button", { name: "Clear" }));
    expect(onclearselection).toHaveBeenCalledTimes(1);

    await fireEvent.click(within(screen.getByRole("list", { name: "Changes" })).getByRole("button", { name: "gone.txt" }), {
      shiftKey: true,
    });
    expect(onselectfile).toHaveBeenCalledWith("gone.txt", "unstaged", { ctrl: false, shift: true });
  });

  it("draws the first rows of a big group, room for the others, and always the selected one", async () => {
    const many: Entry[] = Array.from({ length: 1000 }, (_, i) => ({
      path: `f${String(i).padStart(4, "0")}.cs`,
      kind: "untracked",
      index: null,
      worktree: null,
    }));
    const onstage = vi.fn();
    const view = renderList({ status: status(many), onstage, onunstage: vi.fn() });
    const list = () => screen.getByRole("list", { name: "Untracked" });
    expect(within(list()).getAllByRole("listitem")).toHaveLength(240);
    const room = [...list().querySelectorAll<HTMLElement>("li[aria-hidden]")].map((li) => parseInt(li.style.height.replace("calc(", "")));
    expect(room.reduce((a, b) => a + b)).toBe(760);
    expect(screen.getByRole("heading", { name: /Untracked 1000/ })).toBeInTheDocument();

    await view.rerender({ selected: { path: "f0950.cs", side: "unstaged" } });
    expect(within(list()).getByText("f0950.cs")).toBeInTheDocument();
    expect(within(list()).getAllByRole("listitem")).toHaveLength(360);

    await fireEvent.click(screen.getByRole("button", { name: "Stage all (Untracked)" }));
    expect(onstage.mock.calls[0][0]).toHaveLength(1000);
  });

  it("shows +/− per file from the stats, a line-endings tag instead for those, nothing for LFS files", () => {
    const stats = {
      staged: new Map(),
      unstaged: new Map([
        ["a.cs", { path: "a.cs", added: 12, removed: 3, binary: false, eolOnly: false }],
        ["b.shader", { path: "b.shader", added: 40, removed: 40, binary: false, eolOnly: true }],
      ]),
    };
    const entries: Entry[] = [
      { path: "a.cs", kind: "tracked", index: null, worktree: "modified" },
      { path: "b.shader", kind: "tracked", index: null, worktree: "modified" },
    ];
    renderList({ status: status(entries), stats, onstage: vi.fn(), onunstage: vi.fn() });

    const row = (path: string) => screen.getByText(path, { exact: false }).closest("li")!;
    expect(row("a.cs").querySelector(".stat")).toHaveTextContent("+12 −3");
    expect(row("b.shader").querySelector(".stat")).toBeNull();
    expect(within(row("b.shader")).getByText("line endings")).toBeInTheDocument();
  });

  it("folds a .meta into its asset: one row, staged together", async () => {
    const onstage = vi.fn();
    const entries: Entry[] = [
      { path: "Assets/Buoy.fbx", kind: "untracked", index: null, worktree: null },
      { path: "Assets/Buoy.fbx.meta", kind: "untracked", index: null, worktree: null },
    ];
    renderList({ status: status(entries), onstage, onunstage: vi.fn() });

    expect(rows("Untracked")).toEqual(["?Assets/Buoy.fbx"]);
    expect(screen.getByText("+meta")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: /Untracked 2/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Stage Assets/Buoy.fbx" }));
    expect(onstage).toHaveBeenCalledWith(["Assets/Buoy.fbx", "Assets/Buoy.fbx.meta"]);
  });

  it("in a tree, folds and stages a folder whole", async () => {
    const onstage = vi.fn();
    const onfold = vi.fn();
    const entries: Entry[] = [
      { path: "Assets/Tests/A.cs", kind: "tracked", index: null, worktree: "modified" },
      { path: "Assets/Tests/B.cs", kind: "untracked", index: null, worktree: null },
      { path: "README.md", kind: "tracked", index: null, worktree: "modified" },
    ];
    renderList({ status: status(entries), view: "tree", onstage, onunstage: vi.fn(), onfold });

    const folder = screen.getByRole("button", { name: "Assets/Tests" });
    expect(folder).toHaveAttribute("aria-expanded", "true");
    await fireEvent.click(folder);
    expect(onfold).toHaveBeenCalledWith("changes:Assets/Tests", false);

    await fireEvent.click(screen.getByRole("button", { name: "Stage Assets/Tests/" }));
    expect(onstage).toHaveBeenCalledWith(["Assets/Tests/A.cs", "Assets/Tests/B.cs"]);
    expect(screen.getByRole("button", { name: "Stage Assets/Tests/" })).toHaveTextContent("Stage 2");
  });

  it("filtered, counts what's shown of what's there and stages only that", async () => {
    const onstage = vi.fn();
    renderList({
      status: status(ENTRIES),
      query: parseFilter("gone"),
      onstage,
      onunstage: vi.fn(),
      onclearfilter: vi.fn(),
    });

    expect(screen.getByRole("heading", { name: /^Changes 1 \/ 2/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Stage all (Changes)" }));
    expect(onstage).toHaveBeenCalledWith(["gone.txt"]);
    expect(screen.getByRole("button", { name: "Stage all (Changes)" })).toHaveTextContent("Stage 1");
    expect(screen.getByText("gone", { selector: "mark" })).toBeInTheDocument();
  });

  it("says when the filter left nothing, with a way out", async () => {
    const onclearfilter = vi.fn();
    renderList({ status: status(ENTRIES), query: parseFilter("nothing-like-this"), onstage: vi.fn(), onunstage: vi.fn(), onclearfilter });

    await fireEvent.click(screen.getByRole("button", { name: "Clear filter" }));
    expect(onclearfilter).toHaveBeenCalledTimes(1);
  });

  it("in the Ticks pane, a box stages or unstages, half ticked when part is staged", async () => {
    const onstage = vi.fn();
    const onunstage = vi.fn();
    renderList({ status: status(ENTRIES), pane: "all", onstage, onunstage });

    const box = (name: string) => screen.getByRole("checkbox", { name });
    expect(box("Commit both.txt")).toHaveAttribute("aria-checked", "mixed");
    expect(box("Commit new.txt")).toHaveAttribute("aria-checked", "true");
    expect(box("Commit stray.txt")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByRole("heading", { name: /^Changes 5/ })).toHaveTextContent("3 to commit");

    await fireEvent.click(box("Commit both.txt"));
    await fireEvent.click(box("Commit new.txt"));
    expect(onstage).toHaveBeenCalledWith(["both.txt"]);
    expect(onunstage).toHaveBeenCalledWith(["new.txt"]);
    expect(rows("Conflicts")).toEqual(["!conflict.txt"]);
  });

  it("in the Ticks pane, a box with a write on its way shows where it's going, marked busy, and stays live", async () => {
    const onstage = vi.fn();
    const onunstage = vi.fn();
    const pending = new Map([
      ["stray.txt", { staged: true }],
      ["new.txt", { staged: false }],
    ]);
    renderList({ status: status(ENTRIES), pane: "all", busy: true, pending, onstage, onunstage });

    const box = (name: string) => screen.getByRole("checkbox", { name });
    expect(box("Commit stray.txt")).toHaveAttribute("aria-checked", "true");
    expect(box("Commit stray.txt")).toHaveAttribute("aria-busy", "true");
    expect(box("Commit new.txt")).toHaveAttribute("aria-checked", "false");
    expect(box("Commit gone.txt")).toHaveAttribute("aria-busy", "false");
    expect(box("Commit gone.txt")).toBeEnabled();

    await fireEvent.click(box("Commit stray.txt"));
    expect(onunstage).toHaveBeenCalledWith(["stray.txt"]);
  });

  describe("a file's menu", () => {
    const menuOf = async (list: string, name: string) => {
      await fireEvent.contextMenu(within(screen.getByRole("list", { name: list })).getByText(name).closest("li")!);
      return screen.getAllByRole("menuitem").map((i) => i.textContent?.replace(i.querySelector(".k")?.textContent ?? "", "").trim());
    };
    const LAUNCH = ["Open in VS Code", "Show in Explorer", "Open Windows Terminal here", "Copy path"];
    const withActions = (props: Partial<Props> = {}) => {
      const fileActions = { history: vi.fn(), blame: vi.fn(), compareHead: vi.fn(), stash: vi.fn(), ignore: vi.fn() };
      const calls = { onstage: vi.fn(), onunstage: vi.fn(), ondiscard: vi.fn(), onselectfile: vi.fn() };
      both({ status: status(ENTRIES), ...calls, fileActions, ...props });
      return { ...calls, fileActions };
    };

    it("groups staging, the file's history, then where to open it", async () => {
      const { onstage, ondiscard, fileActions } = withActions();
      expect(await menuOf("Changes", "both.txt")).toEqual([
        "Stage",
        "Stash only this file…",
        "File history",
        "Blame",
        "Compare with HEAD",
        ...LAUNCH,
        "Discard changes…",
      ]);
      expect(screen.getByRole("menu", { name: "both.txt" })).toBeInTheDocument();

      await fireEvent.click(screen.getByRole("menuitem", { name: /^Stage/ }));
      expect(onstage).toHaveBeenCalledWith(["both.txt"]);
      await menuOf("Changes", "both.txt");
      await fireEvent.click(screen.getByRole("menuitem", { name: /Discard/ }));
      expect(ondiscard).toHaveBeenCalledWith(["both.txt"]);
      await menuOf("Changes", "both.txt");
      await fireEvent.click(screen.getByRole("menuitem", { name: "Stash only this file…" }));
      expect(fileActions.stash).toHaveBeenCalledWith(["both.txt"]);
    });

    it("leaves out what doesn't apply: no discard when staged, no history or HEAD for a new file", async () => {
      const { fileActions } = withActions();
      expect(await menuOf("Staged", "both.txt")).not.toContain("Discard changes…");
      await fireEvent.keyDown(window, { key: "Escape" });
      expect(await menuOf("Untracked", "stray.txt")).toEqual(["Stage", "Stash only this file…", "Ignore…", ...LAUNCH, "Discard changes…"]);
      await fireEvent.click(screen.getByRole("menuitem", { name: "Ignore…" }));
      expect(fileActions.ignore).toHaveBeenCalledWith("stray.txt");
      expect(await menuOf("Conflicts", "conflict.txt")).toEqual(["Mark resolved", "File history", "Blame", ...LAUNCH]);
    });

    it("acts on every selected file when the row is one of them", async () => {
      const { onstage, fileActions } = withActions({
        selected: { path: "gone.txt", side: "unstaged" },
        selectedKeys: new Set(["unstaged:both.txt", "unstaged:gone.txt"]),
      });
      const labels = await menuOf("Changes", "gone.txt");
      expect(labels.slice(0, 2)).toEqual(["Stage 2", "Stash only these 2 files…"]);
      expect(labels.at(-1)).toBe("Discard 2…");
      await fireEvent.click(screen.getByRole("menuitem", { name: /^Stage 2/ }));
      expect(onstage).toHaveBeenCalledWith(["both.txt", "gone.txt"]);
      await menuOf("Changes", "gone.txt");
      await fireEvent.click(screen.getByRole("menuitem", { name: /these 2 files/ }));
      expect(fileActions.stash).toHaveBeenCalledWith(["both.txt", "gone.txt"]);
    });

    const IN_FOLDER: Entry[] = [
      { path: "art/a.txt", kind: "tracked", index: null, worktree: "modified" },
      { path: "art/b.txt", kind: "tracked", index: null, worktree: "modified" },
      { path: "c.txt", kind: "tracked", index: null, worktree: "modified" },
    ];

    it("a folder's menu acts on the files inside it", async () => {
      const onfold = vi.fn();
      const { onstage, ondiscard, fileActions } = withActions({ status: status(IN_FOLDER), view: "tree", onfold });
      const pick = async (name: RegExp) => {
        const labels = await menuOf("Changes", "art");
        await fireEvent.click(screen.getByRole("menuitem", { name }));
        return labels;
      };
      expect(await pick(/^Stage/)).toEqual(["Stage 2 files", "Stash only these 2 files…", "Fold", ...LAUNCH, "Discard 2 files…"]);
      expect(onstage).toHaveBeenCalledWith(["art/a.txt", "art/b.txt"]);
      await pick(/^Stash/);
      expect(fileActions.stash).toHaveBeenCalledWith(["art/a.txt", "art/b.txt"]);
      await pick(/^Discard/);
      expect(ondiscard).toHaveBeenCalledWith(["art/a.txt", "art/b.txt"]);
      await pick(/^Fold/);
      expect(onfold).toHaveBeenCalledWith(expect.any(String), false);
    });

    it("a ticked folder's menu unstages it in the Ticks pane", async () => {
      const onunstage = vi.fn();
      const staged = IN_FOLDER.map((e) => ({ ...e, index: "modified" as const, worktree: null }));
      renderList({ status: status(staged), pane: "all", onstage: vi.fn(), onunstage });
      expect(await menuOf("Changes", "art")).toEqual(["Unstage 2 files", "Fold", ...LAUNCH]);
      await fireEvent.click(screen.getByRole("menuitem", { name: /^Unstage/ }));
      expect(onunstage).toHaveBeenCalledWith(["art/a.txt", "art/b.txt"]);
    });

    it("offers the lock where locks work", async () => {
      const onlock = vi.fn();
      withActions({ locksSupported: true, status: status(ENTRIES.map((e) => ({ ...e, lfs: true }))), onlock });
      expect(await menuOf("Changes", "both.txt")).toContain("Lock file");
      await fireEvent.click(screen.getByRole("menuitem", { name: "Lock file" }));
      expect(onlock).toHaveBeenCalledWith("both.txt");
    });
  });

  it("right-click on a file offers the editor, Explorer, a terminal there and its path", async () => {
    const calls = mockCommands({ launch_in_repo: () => null });
    render({ status: status(ENTRIES) });

    await fireEvent.contextMenu(within(screen.getByRole("list", { name: "Staged" })).getByText("new.txt").closest("li")!);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Open Windows Terminal here" }));
    await vi.waitFor(() =>
      expect(calls).toEqual([
        { cmd: "launch_in_repo", args: { root: "C:/work/repo", path: "new.txt", target: { kind: "terminal", terminal: "windowsTerminal" } } },
      ]),
    );

    await fireEvent.contextMenu(within(screen.getByRole("list", { name: "Changes" })).getByText("gone.txt").closest("li")!);
    expect(screen.getByRole("menuitem", { name: "Open in VS Code" }), "a deleted file isn't on disk").toBeDisabled();
  });
});
