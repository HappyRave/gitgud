import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CommitDetail as Detail, FileDiff } from "$lib/api";
import { revisionFilterFor } from "$lib/changes/state.svelte";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import CommitDetail from "./CommitDetail.svelte";

const ID = "a".repeat(40);

/** The file list's rows: the diff's bar names its file too. */
const rows = () => within(screen.getByRole("list", { name: "Changed files" }));
const findRow = (path: string) => vi.waitFor(() => rows().getByTitle(path));

const DETAIL: Detail = {
  id: ID,
  shortId: "aaaaaaa",
  subject: "Fix the frobnicator",
  body: "It was frobbing twice.\n\nCloses #12.",
  author: { name: "Ada", email: "ada@example.invalid", time: 1_700_000_000 },
  committer: { name: "Ada", email: "ada@example.invalid", time: 1_700_000_000 },
  parents: ["b".repeat(40)],
  files: [
    { path: "src/frob.rs", change: "modified" },
    { path: "tests/frob.rs", change: "added" },
  ],
};

const diffOf = (path: string): FileDiff => ({
  path,
  binary: false,
  hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines: [{ kind: "added", old: null, new: 1, text: `in ${path}` }] }],
});

function setup(extra: Parameters<typeof mockCommands>[0] = {}) {
  const calls = mockCommands({
    commit_detail: () => DETAIL,
    file_diff: ({ path }) => diffOf(path),
    diff_stats: () => [],
    ...extra,
  });
  const onclose = vi.fn();
  const view = render(CommitDetail, { repoId: 2, commit: ID, onclose });
  return { calls, onclose, view };
}

describe("CommitDetail", () => {
  it("shows the message, author, id and parents", async () => {
    setup();

    expect(await screen.findByRole("heading", { name: "Fix the frobnicator" })).toBeInTheDocument();
    expect(screen.getByText(/It was frobbing twice\./)).toBeInTheDocument();
    expect(screen.getByText(/Ada <ada@example.invalid>/)).toBeInTheDocument();
    expect(screen.getByText(ID)).toBeInTheDocument();
    expect(screen.getByText("bbbbbbb")).toBeInTheDocument();
  });

  it("opens on the first file matching the history's find, scrolled to and marked", async () => {
    const calls = mockCommands({ commit_detail: () => DETAIL, file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    const scrolled = vi.fn();
    Element.prototype.scrollIntoView = scrolled;
    try {
      render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), findQuery: "TESTS/" });

      const row = await findRow("tests/frob.rs");
      expect(row).toHaveAttribute("aria-pressed", "true");
      expect([...row.querySelectorAll("mark")].map((m) => m.textContent)).toEqual(["tests", "/"]);
      expect(rows().getByTitle("src/frob.rs").querySelector("mark")).toBeNull();
      await vi.waitFor(() => expect(scrolled).toHaveBeenCalled());
      expect(scrolled.mock.contexts[0]).toBe(row);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "file_diff" && (c.args as { path: string }).path === "tests/frob.rs")).toBe(true));
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });

  it("opens on the first file when nothing matches the find", async () => {
    mockCommands({ commit_detail: () => DETAIL, file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), findQuery: "frobnicator" });
    expect(await findRow("src/frob.rs")).toHaveAttribute("aria-pressed", "true");
  });

  it("right-click on a file offers its History and Blame at this commit", async () => {
    mockCommands({ commit_detail: () => DETAIL, file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    const onhistory = vi.fn();
    const onblame = vi.fn();
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), onhistory, onblame });

    await fireEvent.contextMenu(await findRow("tests/frob.rs"));
    await fireEvent.click(screen.getByRole("menuitem", { name: "File history" }));
    expect(onhistory).toHaveBeenCalledWith("tests/frob.rs");

    await fireEvent.contextMenu(rows().getByTitle("tests/frob.rs"));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Blame" }));
    expect(onblame).toHaveBeenCalledWith("tests/frob.rs", ID);
  });

  it("compares Ctrl+clicked files side by side, each at its own version", async () => {
    const files: Detail["files"] = [
      { path: "Art/a.png", change: "added" },
      { path: "Art/b.png", change: "modified" },
      { path: "Art/c.png", change: "deleted" },
      { path: "src/frob.rs", change: "modified" },
    ];
    mockCommands({ commit_detail: () => ({ ...DETAIL, files }), file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn() });

    await fireEvent.click(await findRow("Art/c.png"), { ctrlKey: true });
    await fireEvent.contextMenu(rows().getByTitle("Art/c.png"));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Compare 2 files" }));

    const pane = screen.getByRole("region", { name: "Compare files" });
    const src = (alt: string) => decodeURIComponent(within(pane).getAllByAltText(alt)[0].getAttribute("src")!);
    expect(src("a.png")).toMatch(/path=Art\/a\.png&at=commit&commit=a{40}/);
    expect(src("c.png")).toMatch(/path=Art\/c\.png&at=parent&commit=a{40}/);

    await fireEvent.click(rows().getByTitle("src/frob.rs"), { ctrlKey: true });
    await fireEvent.contextMenu(rows().getByTitle("src/frob.rs"));
    expect(screen.getByRole("menuitem", { name: /Compare 3 files/ })).toBeDisabled();
    await fireEvent.keyDown(window, { key: "Escape" });

    await fireEvent.click(rows().getByTitle("Art/b.png"));
    expect(screen.queryByRole("region", { name: "Compare files" })).not.toBeInTheDocument();
  });

  it("shows the commit's actions in a row under the diff", async () => {
    mockCommands({ commit_detail: () => DETAIL, file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    const revert = vi.fn();
    const actions = vi.fn((d: Detail) => [
      { label: "New branch here…", run: vi.fn() },
      { label: `Revert ${d.shortId}…`, run: revert },
      { label: "Reset main to here…", disabled: true, run: vi.fn() },
    ]);
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), actions });

    const slot = await screen.findByRole("group", { name: "Commit actions" });
    await fireEvent.click(within(slot).getByRole("button", { name: "Revert aaaaaaa…" }));
    expect(revert).toHaveBeenCalledTimes(1);
    expect(within(slot).getByRole("button", { name: "Reset main to here…" })).toBeDisabled();
  });

  describe("in a short window", () => {
    const names = ["New branch here…", "Cherry-pick", "Revert…", "Reset main to here…", "Tag…"];
    function fold(props = {}) {
      mockCommands({ commit_detail: () => DETAIL, file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
      const run = vi.fn();
      const actions = () => names.map((label) => ({ label, run: () => run(label) }));
      render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), foldDiff: true, actions, ...props });
      return run;
    }
    const section = () => screen.getByRole("region", { name: "Commit" });

    it("opens a clicked file over the list, and Files or Esc goes back to it", async () => {
      fold();
      await findRow("tests/frob.rs");
      expect(section()).toHaveClass("fold");
      expect(section()).not.toHaveClass("open");

      await fireEvent.click(rows().getByTitle("tests/frob.rs"));
      expect(section()).toHaveClass("open");
      await fireEvent.click(screen.getByRole("button", { name: /^Files/ }));
      expect(section()).not.toHaveClass("open");

      await fireEvent.click(rows().getByTitle("tests/frob.rs"));
      const page = vi.fn();
      window.addEventListener("keydown", page);
      await fireEvent.keyDown(document.body, { key: "Escape" });
      expect(section()).not.toHaveClass("open");
      expect(page, "the tab's own Esc closes the details").not.toHaveBeenCalled();
      await fireEvent.keyDown(document.body, { key: "Escape" });
      expect(page).toHaveBeenCalledTimes(1);
      window.removeEventListener("keydown", page);
    });

    it("leaves Esc to a dialog over the page", async () => {
      fold({ suspended: true });
      await fireEvent.click(await findRow("tests/frob.rs"));
      await fireEvent.keyDown(document.body, { key: "Escape" });
      expect(section()).toHaveClass("open");
    });

    it("stays on the list while files are picked with Ctrl", async () => {
      fold();
      await fireEvent.click(await findRow("tests/frob.rs"), { ctrlKey: true });
      expect(section()).not.toHaveClass("open");
    });

    it("shows three actions and keeps the rest behind More actions", async () => {
      const run = fold();
      const acts = within(await screen.findByRole("group", { name: "Commit actions" }));
      expect(acts.getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual([...names.slice(0, 3), "More actions"]);
      await fireEvent.click(acts.getByRole("button", { name: "More actions" }));
      expect(screen.getAllByRole("menuitem").map((m) => m.textContent?.trim())).toEqual(names.slice(3));
      await fireEvent.click(screen.getByRole("menuitem", { name: "Tag…" }));
      expect(run).toHaveBeenCalledExactlyOnceWith("Tag…");
    });
  });

  it("keeps the two body lines for a commit without a body", async () => {
    mockCommands({ commit_detail: () => ({ ...DETAIL, body: "" }), file_diff: ({ path }) => diffOf(path), diff_stats: () => [] });
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn() });

    const body = await screen.findByText("No description");
    expect(body).toHaveClass("body", "clamp", "none");
    expect(screen.queryByRole("button", { name: "More" })).toBeNull();
  });

  it("folds a long message to two lines, More unfolds it", async () => {
    setup();

    const body = await screen.findByText(/It was frobbing twice\./);
    expect(body).toHaveClass("clamp");
    await fireEvent.click(screen.getByRole("button", { name: "More" }));
    expect(body).not.toHaveClass("clamp");
  });

  const diffLine = (text: string) => (_: string, el: Element | null) => el?.tagName === "TD" && el.textContent === text;

  it("lists changed files and opens the first one's diff", async () => {
    const { calls } = setup();

    expect(await screen.findByText(diffLine("+in src/frob.rs"))).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /src\/frob\.rs/ })).toHaveAttribute("aria-pressed", "true");
    expect(calls.find((c) => c.cmd === "commit_detail")?.args).toEqual({ id: 2, commit: ID });
    expect(calls.find((c) => c.cmd === "file_diff")?.args).toEqual({ id: 2, target: { kind: "commit", commit: ID }, path: "src/frob.rs" });
  });

  it("switches the diff to another file, asking for each diff once", async () => {
    const { calls } = setup();
    await screen.findByText(diffLine("+in src/frob.rs"));

    await fireEvent.click(screen.getByRole("button", { name: /tests\/frob\.rs/ }));

    expect(await screen.findByText(diffLine("+in tests/frob.rs"))).toBeInTheDocument();
    expect(screen.queryByText(diffLine("+in src/frob.rs"))).not.toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "file_diff").map((c) => (c.args as { path: string }).path)).toEqual([
      "src/frob.rs",
      "tests/frob.rs",
    ]);
  });

  it("names a root commit", async () => {
    setup({ commit_detail: () => ({ ...DETAIL, parents: [] }) });

    expect(await screen.findByText("none (root commit)")).toBeInTheDocument();
  });

  it("shows an error from Rust", async () => {
    setup({
      commit_detail: () => {
        throw "could not read the repository: object not found";
      },
    });

    expect(await screen.findByRole("alert")).toHaveTextContent("object not found");
  });

  it("goes back to the working copy", async () => {
    const { onclose } = setup();

    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));

    expect(onclose).toHaveBeenCalled();
  });

  it("drops a late answer for a commit no longer shown", async () => {
    let release!: () => void;
    const other = "c".repeat(40);
    const { view } = setup({
      commit_detail: ({ commit }) =>
        commit === ID ? new Promise<Detail>((r) => (release = () => r(DETAIL))) : { ...DETAIL, id: other, subject: "Other" },
    });

    await view.rerender({ repoId: 2, commit: other, onclose: () => {} });
    await screen.findByRole("heading", { name: "Other" });
    release();
    await new Promise((r) => setTimeout(r, 10));

    expect(screen.getByRole("heading", { name: "Other" })).toBeInTheDocument();
  });

  it.each(["Art/a.png", "Art/a.png.meta"])("moves to another commit while %s shows", async (path) => {
    const files: Detail["files"] = [{ path, change: "modified" }];
    const { view } = setup({
      commit_detail: ({ commit }) => ({ ...DETAIL, id: commit, subject: `Commit ${commit[0]}`, files }),
      file_diff: () => ({ path, binary: true, hunks: [] }),
      sprite_sheet: () => ({ mode: "single", before: [], after: [], changes: [] }),
    });
    const showsImageOf = (commit: string) =>
      vi.waitFor(() => expect(screen.getAllByRole("img").some((i) => i.getAttribute("src")?.includes(commit))).toBe(true));
    await showsImageOf(ID);

    const other = "c".repeat(40);
    await view.rerender({ repoId: 2, commit: other, onclose: vi.fn() });

    expect(await screen.findByRole("heading", { name: "Commit c" })).toBeInTheDocument();
    await showsImageOf(other);
  });

  describe("tree and filter", () => {
    const FILES: Detail["files"] = [
      { path: "Assets/Docs/Boat.md", change: "modified" },
      { path: "Assets/Docs/Boat.md.meta", change: "modified" },
      { path: "Assets/Scripts/Boat.cs", change: "modified" },
      { path: "Assets/Scripts/Wave.cs", change: "added" },
      { path: "README.md", change: "modified" },
    ];
    const STATS = [
      { path: "Assets/Scripts/Boat.cs", added: 4, removed: 1, binary: false, eolOnly: false },
      { path: "Assets/Scripts/Wave.cs", added: 10, removed: 0, binary: false, eolOnly: false },
      { path: "README.md", added: 2, removed: 2, binary: false, eolOnly: true },
    ];
    const filterField = () => screen.getByRole("textbox", { name: "Filter changed files" });

    afterEach(() => {
      revisionFilterFor(2).clear();
      revisionFilterFor(2).folds = new Map();
      prefs.changesView = "list";
    });

    function setupTree() {
      prefs.changesView = "tree";
      return setup({ commit_detail: () => ({ ...DETAIL, files: FILES }), diff_stats: () => STATS });
    }

    it("draws folders with their counts and line totals, a .meta in its asset's row, +/− per file", async () => {
      setupTree();

      const scripts = await screen.findByRole("button", { name: "Scripts", expanded: true });
      const row = scripts.closest("li")!;
      expect(row).toHaveTextContent("2");
      await vi.waitFor(() => expect(row).toHaveTextContent("+14 −1"));
      expect(rows().getByTitle("Assets/Docs/Boat.md").closest("li")).toHaveTextContent("+meta");
      expect(rows().queryByTitle("Assets/Docs/Boat.md.meta")).toBeNull();
      expect(rows().getByTitle("README.md").closest("li")).toHaveTextContent("line endings");

      await fireEvent.click(scripts);
      expect(rows().queryByTitle("Assets/Scripts/Boat.cs")).toBeNull();
    });

    it("offers List and Tree only, shared with the working copy's choice; Ticks draws the tree", async () => {
      prefs.changesView = "ticks";
      setup({ commit_detail: () => ({ ...DETAIL, files: FILES }) });

      const views = await screen.findByRole("radiogroup", { name: "File view" });
      expect(within(views).getAllByRole("radio").map((r) => r.textContent)).toEqual(["List", "Tree"]);
      expect(within(views).getByRole("radio", { name: "Tree" })).toHaveAttribute("aria-checked", "true");

      await fireEvent.click(within(views).getByRole("radio", { name: "List" }));
      expect(prefs.changesView).toBe("list");
      expect(screen.queryByRole("button", { name: "Scripts" })).toBeNull();
    });

    it("filters by path and type, counts what shows, and keeps the filter for the next commit", async () => {
      const { view } = setupTree();
      await findRow("Assets/Scripts/Boat.cs");

      await fireEvent.input(filterField(), { target: { value: "boat" } });
      expect(rows().queryByTitle("Assets/Scripts/Wave.cs")).toBeNull();
      expect(rows().getByTitle("Assets/Scripts/Boat.cs")).toBeInTheDocument();
      expect(screen.getByText("3 / 5")).toBeInTheDocument();

      await fireEvent.click(screen.getByRole("button", { name: /^\.cs/ }));
      expect(rows().queryByTitle("Assets/Docs/Boat.md")).toBeNull();

      await view.rerender({ repoId: 2, commit: "c".repeat(40), onclose: vi.fn() });
      expect(await findRow("Assets/Scripts/Boat.cs")).toBeInTheDocument();
      expect(filterField()).toHaveValue("boat");
      expect(rows().queryByTitle("README.md")).toBeNull();
    });

    it("says when nothing matches, and Clear filter brings the files back", async () => {
      setupTree();
      await findRow("README.md");

      await fireEvent.input(filterField(), { target: { value: "nothing-here" } });
      const note = screen.getByText(/No file matches the filter/);
      await fireEvent.click(within(note).getByRole("button", { name: "Clear filter" }));
      expect(rows().getByTitle("README.md")).toBeInTheDocument();
    });

    it("opens on the first file the filter shows", async () => {
      revisionFilterFor(2).text = "wave";
      setupTree();

      expect(await findRow("Assets/Scripts/Wave.cs")).toHaveAttribute("aria-pressed", "true");
    });

    it("Ctrl+F inside the details focuses the filter", async () => {
      setupTree();
      const row = await findRow("README.md");

      await fireEvent.keyDown(row, { key: "f", ctrlKey: true });
      expect(filterField()).toHaveFocus();
    });

    it("Ctrl+click on a folder picks every file inside, opening its folds", async () => {
      setupTree();
      const scripts = await screen.findByRole("button", { name: "Scripts" });
      await fireEvent.click(scripts);
      expect(scripts).toHaveAttribute("aria-expanded", "false");

      await fireEvent.click(scripts, { ctrlKey: true });
      expect(scripts).toHaveAttribute("aria-expanded", "true");
      expect(rows().getByTitle("Assets/Scripts/Boat.cs")).toHaveAttribute("aria-pressed", "true");
      expect(rows().getByTitle("Assets/Scripts/Wave.cs")).toHaveAttribute("aria-pressed", "true");
      expect(rows().getByTitle("README.md")).toHaveAttribute("aria-pressed", "false");
    });
  });

  it("shows a loading bar while a slow structural diff loads", async () => {
    prefs.views = { prefab: "structure" };
    let finish!: () => void;
    const structural = { path: "Gun.prefab", addedObjects: 1, removedObjects: 0, modifiedProperties: 0, objects: [] };
    setup({
      commit_detail: () => ({ ...DETAIL, files: [{ path: "Gun.prefab", change: "modified" }] }),
      unity_diff: () => new Promise((resolve) => (finish = () => resolve(structural))),
    });

    expect(await screen.findByRole("progressbar", { name: "Loading structural diff…" })).toBeInTheDocument();
    finish();
    expect(await screen.findByText("+1 object")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });
});
