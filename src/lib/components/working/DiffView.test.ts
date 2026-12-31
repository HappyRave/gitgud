import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { FileDiff } from "$lib/api";
import DiffView from "./DiffView.svelte";

const DIFF: FileDiff = {
  path: "src/a.rs",
  binary: false,
  hunks: [
    {
      oldStart: 1,
      oldLines: 2,
      newStart: 1,
      newLines: 2,
      lines: [
        { kind: "context", old: 1, new: 1, text: "fn main() {" },
        { kind: "removed", old: 2, new: null, text: "    old();" },
        { kind: "added", old: null, new: 2, text: "    new();" },
      ],
    },
    {
      oldStart: 40,
      oldLines: 1,
      newStart: 40,
      newLines: 0,
      lines: [{ kind: "removed", old: 40, new: null, text: "}" }],
    },
  ],
};

const rows = () =>
  within(screen.getByRole("region", { name: "Diff of src/a.rs" }))
    .getAllByRole("row")
    .map((tr) => [
      tr.className.split(" ").find((c) => ["context", "added", "removed", "hunk"].includes(c)),
      tr.textContent!.trim(),
    ]);

describe("DiffView", () => {
  it("cuts a huge line, and showing more of it doesn't pick the line", async () => {
    const line = { kind: "added" as const, old: null, new: 1, text: "x".repeat(5_000) };
    const diff: FileDiff = { ...DIFF, hunks: [{ oldStart: 0, oldLines: 0, newStart: 1, newLines: 1, lines: [line] }] };
    render(DiffView, { diff, lineActions: [{ label: "Stage lines", run: vi.fn() }] });
    const more = screen.getByRole("button", { name: "Show more" });
    const row = more.closest("tr")!;
    expect(row).toHaveTextContent("[3,000 characters hidden]");
    expect(row.textContent!.length).toBeLessThan(2_100);
    expect(await fireEvent.keyDown(more, { key: "Enter" })).toBe(true);
    await fireEvent.click(more);
    expect(row.textContent).toContain(line.text);
    expect(row).toHaveAttribute("aria-selected", "false");
  });

  it.each([false, true])("brings a change far into a huge line into view (split: %s)", (split) => {
    const at = (kind: "removed" | "added", word: string) => ({
      kind,
      old: kind === "removed" ? 1 : null,
      new: kind === "added" ? 1 : null,
      text: `${"x".repeat(3_000)}${word}${"y".repeat(3_000)}`,
    });
    const lines = [at("removed", "before"), at("added", "after")];
    render(DiffView, { diff: { ...DIFF, hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, lines }] }, split });
    expect(screen.getByText(/xbeforey/)).toBeInTheDocument();
    expect(screen.getByText(/xaftery/)).toBeInTheDocument();
  });

  it("shows hunk headers and every line with its numbers and sign", () => {
    render(DiffView, { diff: DIFF });

    expect(rows()).toEqual([
      ["hunk", "@@ -1,2 +1,2 @@"],
      ["context", "11 fn main() {"],
      ["removed", "2-    old();"],
      ["added", "2+    new();"],
      ["hunk", "@@ -40 +40,0 @@"],
      ["removed", "40-}"],
    ]);
  });

  it("puts each action on every hunk's own header row", async () => {
    const stage = vi.fn();
    const discard = vi.fn();
    render(DiffView, {
      diff: DIFF,
      hunkActions: [
        { label: "Discard hunk", run: discard },
        { label: "Stage hunk", run: stage },
      ],
    });

    await fireEvent.click(screen.getByRole("button", { name: "Stage hunk @@ -40 +40,0 @@" }));
    await fireEvent.click(screen.getByRole("button", { name: "Discard hunk @@ -1,2 +1,2 @@" }));

    expect(stage).toHaveBeenCalledWith(DIFF.hunks[1]);
    expect(discard).toHaveBeenCalledWith(DIFF.hunks[0]);
    expect(screen.getAllByRole("button")).toHaveLength(4);
  });

  it("disables hunk actions while busy, and has none without an action", () => {
    const { unmount } = render(DiffView, {
      diff: DIFF,
      busy: true,
      hunkActions: [{ label: "Stage hunk", run: () => {} }],
    });
    for (const b of screen.getAllByRole("button")) {
      expect(b).toBeDisabled();
    }
    unmount();

    render(DiffView, { diff: DIFF });
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("says when a file is binary", () => {
    render(DiffView, { diff: { path: "img.png", binary: true, hunks: [] } });

    expect(screen.getByText("Binary file, no text diff.")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });

  it("renders LFS binary card with OID, hydration, delta, and Fetch action for non-image assets", async () => {
    const onfetchlfs = vi.fn(async () => {});
    const afterMeta = { size: 2 * 1024 * 1024, lfs: true, oid: "12".repeat(32), hydrated: false };
    render(DiffView, {
      diff: {
        path: "Assets/Model.fbx",
        binary: true,
        hunks: [],
        binaryMeta: {
          before: { size: 1024 * 1024, lfs: true, oid: "34".repeat(32), hydrated: true },
          after: afterMeta,
        },
      },
      onfetchlfs,
    });

    const card = screen.getByRole("region", { name: "Binary details for Assets/Model.fbx" });
    expect(card).toHaveTextContent("FBX");
    expect(card).toHaveTextContent("1.0 MB larger");
    expect(card).toHaveTextContent("Downloaded");
    expect(card).toHaveTextContent("Not downloaded");

    await fireEvent.click(within(card).getByRole("button", { name: "Fetch LFS object (2.0 MB)" }));
    expect(onfetchlfs).toHaveBeenCalledWith("after", afterMeta);
  });

  it("says when only the mode changed", () => {
    render(DiffView, { diff: { path: "run.sh", binary: false, hunks: [] } });

    expect(screen.getByText("No content changes.")).toBeInTheDocument();
  });

  it("renders syntax tokens and intra-line spans without altering text content", () => {
    const view = render(DiffView, { diff: DIFF });
    expect(view.container.querySelector(".tok-kw")?.textContent).toBe("fn");
    expect(view.container.querySelectorAll(".chg").length).toBeGreaterThan(0);
    expect(rows()).toEqual([
      ["hunk", "@@ -1,2 +1,2 @@"],
      ["context", "11 fn main() {"],
      ["removed", "2-    old();"],
      ["added", "2+    new();"],
      ["hunk", "@@ -40 +40,0 @@"],
      ["removed", "40-}"],
    ]);
  });

  it("draws a long diff's first blocks and leaves the rest as spacers until they near the view", async () => {
    let near: IntersectionObserverCallback = () => {};
    vi.stubGlobal(
      "IntersectionObserver",
      class {
        constructor(callback: IntersectionObserverCallback) {
          near = callback;
        }
        observe() {}
        unobserve() {}
        disconnect() {}
      },
    );
    const lines = Array.from({ length: 1000 }, (_, i) => ({ kind: "added" as const, old: null, new: i + 1, text: `line ${i}` }));
    const view = render(DiffView, {
      diff: { path: "big.txt", binary: false, hunks: [{ oldStart: 0, oldLines: 0, newStart: 1, newLines: 1000, lines }] },
    });

    expect(screen.getByText("line 398")).toBeInTheDocument();
    expect(screen.queryByText("line 399")).not.toBeInTheDocument();
    const spacers = view.container.querySelectorAll("tr.spacer");
    // 1,001 rows (header + lines) in blocks of 200: two drawn, four spacers.
    expect(spacers).toHaveLength(4);

    near([{ target: spacers[0].parentElement!, isIntersecting: true } as unknown as IntersectionObserverEntry], {} as IntersectionObserver);
    expect(await screen.findByText("line 399")).toBeInTheDocument();
    expect(view.container.querySelectorAll("tr.spacer")).toHaveLength(3);
    vi.unstubAllGlobals();
  });

  it("draws the block of a far hunk when the keys move to it", async () => {
    const hunk = (start: number) => ({
      oldStart: start,
      oldLines: 0,
      newStart: start,
      newLines: 300,
      lines: Array.from({ length: 300 }, (_, i) => ({ kind: "added" as const, old: null, new: start + i, text: `h${start} ${i}` })),
    });
    const view = render(DiffView, { diff: { path: "big.txt", binary: false, hunks: [hunk(1), hunk(1000)] }, focused: 0 });
    expect(screen.queryByText("h1000 299")).not.toBeInTheDocument();

    await view.rerender({ focused: 1 });

    expect(await screen.findByText("h1000 0")).toBeInTheDocument();
  });

  it("Space picks a changed line from the keyboard, and the line actions take the hunk buttons' place", async () => {
    const run = vi.fn();
    render(DiffView, {
      diff: DIFF,
      hunkActions: [{ label: "Stage hunk", run: vi.fn() }],
      lineActions: [{ label: (n: number) => `Stage ${n} lines`, run }],
    });
    const line = screen.getAllByRole("row").find((r) => r.textContent!.includes("old();"))!;
    expect(line).toHaveAttribute("tabindex", "0");
    await fireEvent.keyDown(line, { key: " " });
    expect(screen.getAllByRole("button", { name: /^Stage hunk/ })).toHaveLength(1);

    await fireEvent.click(screen.getByRole("button", { name: "Stage 1 lines" }));
    expect(run).toHaveBeenCalledOnce();
    expect(screen.getAllByRole("button", { name: /^Stage hunk/ })).toHaveLength(2);
  });

  it("selects individual and Shift+click range of lines and dispatches lineActions", async () => {
    const multi: FileDiff = {
      path: "src/a.rs",
      binary: false,
      hunks: [
        {
          oldStart: 1,
          oldLines: 3,
          newStart: 1,
          newLines: 4,
          lines: [
            { kind: "context", old: 1, new: 1, text: "fn f() {" },
            { kind: "removed", old: 2, new: null, text: "    old_a();" },
            { kind: "added", old: null, new: 2, text: "    new_a();" },
            { kind: "added", old: null, new: 3, text: "    new_b();" },
          ],
        },
      ],
    };
    const stageLines = vi.fn();
    render(DiffView, {
      diff: multi,
      lineActions: [{ label: (n) => `Stage ${n} lines`, run: stageLines }],
    });

    await fireEvent.click(screen.getByText("old_a"));
    await fireEvent.click(screen.getByText("new_b"), { shiftKey: true });

    const btn = screen.getByRole("button", { name: "Stage 3 lines" });
    await fireEvent.click(btn);

    expect(stageLines).toHaveBeenCalledWith({
      hunk: { oldStart: 1, oldLines: 3, newStart: 1, newLines: 4 },
      lines: [1, 2, 3],
    });
  });
});
