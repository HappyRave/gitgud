import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { CommitDetail as Detail, FileDiff } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import CommitDetail from "./CommitDetail.svelte";

const ID = "a".repeat(40);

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
    commit_file_diff: ({ path }) => diffOf(path),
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
    const calls = mockCommands({ commit_detail: () => DETAIL, commit_file_diff: ({ path }) => diffOf(path) });
    const scrolled = vi.fn();
    Element.prototype.scrollIntoView = scrolled;
    try {
      render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), findQuery: "TESTS/" });

      const row = await screen.findByTitle("tests/frob.rs");
      expect(row).toHaveAttribute("aria-pressed", "true");
      expect(row.querySelector("mark")).toHaveTextContent("tests/");
      expect(screen.getByTitle("src/frob.rs").querySelector("mark")).toBeNull();
      await vi.waitFor(() => expect(scrolled).toHaveBeenCalled());
      expect(scrolled.mock.contexts[0]).toBe(row);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "commit_file_diff" && (c.args as { path: string }).path === "tests/frob.rs")).toBe(true));
    } finally {
      delete (Element.prototype as Partial<Element>).scrollIntoView;
    }
  });

  it("opens on the first file when nothing matches the find", async () => {
    mockCommands({ commit_detail: () => DETAIL, commit_file_diff: ({ path }) => diffOf(path) });
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), findQuery: "frobnicator" });
    expect(await screen.findByTitle("src/frob.rs")).toHaveAttribute("aria-pressed", "true");
  });

  it("right-click on a file offers its History and Blame at this commit", async () => {
    mockCommands({ commit_detail: () => DETAIL, commit_file_diff: ({ path }) => diffOf(path) });
    const onhistory = vi.fn();
    const onblame = vi.fn();
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn(), onhistory, onblame });

    await fireEvent.contextMenu(await screen.findByTitle("tests/frob.rs"));
    await fireEvent.click(screen.getByRole("menuitem", { name: "History" }));
    expect(onhistory).toHaveBeenCalledWith("tests/frob.rs");

    await fireEvent.contextMenu(screen.getByTitle("tests/frob.rs"));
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
    mockCommands({ commit_detail: () => ({ ...DETAIL, files }), commit_file_diff: ({ path }) => diffOf(path) });
    render(CommitDetail, { repoId: 2, commit: ID, onclose: vi.fn() });

    await fireEvent.click(await screen.findByTitle("Art/c.png"), { ctrlKey: true });
    await fireEvent.contextMenu(screen.getByTitle("Art/c.png"));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Compare 2 files" }));

    const pane = screen.getByRole("region", { name: "Compare files" });
    const src = (alt: string) => decodeURIComponent(within(pane).getAllByAltText(alt)[0].getAttribute("src")!);
    expect(src("a.png")).toMatch(/path=Art\/a\.png&at=commit&commit=a{40}/);
    expect(src("c.png")).toMatch(/path=Art\/c\.png&at=parent&commit=a{40}/);

    await fireEvent.click(screen.getByTitle("src/frob.rs"), { ctrlKey: true });
    await fireEvent.contextMenu(screen.getByTitle("src/frob.rs"));
    expect(screen.getByRole("menuitem", { name: /Compare 3 files/ })).toBeDisabled();
    await fireEvent.keyDown(window, { key: "Escape" });

    await fireEvent.click(screen.getByTitle("Art/b.png"));
    expect(screen.queryByRole("region", { name: "Compare files" })).not.toBeInTheDocument();
  });

  it("shows the commit's actions in a row under the diff", async () => {
    mockCommands({ commit_detail: () => DETAIL, commit_file_diff: ({ path }) => diffOf(path) });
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

  it("keeps the two body lines for a commit without a body", async () => {
    mockCommands({ commit_detail: () => ({ ...DETAIL, body: "" }), commit_file_diff: ({ path }) => diffOf(path) });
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
    expect(calls.find((c) => c.cmd === "commit_file_diff")?.args).toEqual({ id: 2, commit: ID, path: "src/frob.rs" });
  });

  it("switches the diff to another file, asking for each diff once", async () => {
    const { calls } = setup();
    await screen.findByText(diffLine("+in src/frob.rs"));

    await fireEvent.click(screen.getByRole("button", { name: /tests\/frob\.rs/ }));

    expect(await screen.findByText(diffLine("+in tests/frob.rs"))).toBeInTheDocument();
    expect(screen.queryByText(diffLine("+in src/frob.rs"))).not.toBeInTheDocument();
    expect(calls.filter((c) => c.cmd === "commit_file_diff").map((c) => (c.args as { path: string }).path)).toEqual([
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

  it("shows a loading bar while a slow structural diff loads", async () => {
    prefs.views = { prefab: "structure" };
    let finish!: () => void;
    const structural = { path: "Gun.prefab", addedObjects: 1, removedObjects: 0, modifiedProperties: 0, objects: [] };
    setup({
      commit_detail: () => ({ ...DETAIL, files: [{ path: "Gun.prefab", change: "modified" }] }),
      commit_unity_diff: () => new Promise((resolve) => (finish = () => resolve(structural))),
    });

    expect(await screen.findByRole("progressbar", { name: "Loading structural diff…" })).toBeInTheDocument();
    finish();
    expect(await screen.findByText("+1 objects")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });
});
