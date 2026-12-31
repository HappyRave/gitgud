import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { ConflictText } from "$lib/api";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import TextMerge from "./TextMerge.svelte";

const long = (prefix: string, n: number) => Array.from({ length: n }, (_, i) => `${prefix}${i + 1}`);

const TEXT: ConflictText = {
  finalNewline: true,
  chunks: [
    { kind: "same", lines: long("top", 10) },
    { kind: "conflict", yours: ["y1"], base: ["b1"], theirs: ["t1"] },
    { kind: "same", lines: ["mid"] },
    { kind: "conflict", yours: ["y2"], base: ["b2"], theirs: [] },
  ],
};

function setup(props: { note?: string; text?: ConflictText | (() => never) } = {}) {
  const text = props.text ?? TEXT;
  const calls = mockCommands({ conflict_text: typeof text === "function" ? text : () => text });
  const onsave = vi.fn();
  const onunmergeable = vi.fn();
  render(TextMerge, {
    repoId: 2,
    path: "src/a.cs",
    revision: 0,
    note: props.note,
    yoursLabel: "main",
    theirsLabel: "other",
    onsave,
    onunmergeable,
  });
  return { calls, onsave, onunmergeable };
}

const key = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);
const save = () => screen.getByRole("button", { name: /Save and mark resolved/ });

describe("TextMerge", () => {
  it("drops the picks when the hunks changed, even with as many of them", async () => {
    let text = TEXT;
    mockCommands({ conflict_text: () => text });
    const props = { repoId: 2, path: "src/a.cs", revision: 0, yoursLabel: "main", theirsLabel: "other", onsave: vi.fn(), onunmergeable: vi.fn() };
    const view = render(TextMerge, props);
    await screen.findByText("Conflict 1 of 2");
    await key({ key: "ArrowLeft", altKey: true });
    await key({ key: "ArrowLeft", altKey: true });
    expect(save()).toBeEnabled();

    text = { ...TEXT, chunks: TEXT.chunks.map((c, i) => (i === 1 ? { ...c, theirs: ["later step"] } : c)) as ConflictText["chunks"] };
    await view.rerender({ ...props, revision: 1 });
    expect(await screen.findByText("later step")).toBeInTheDocument();
    expect(save()).toBeDisabled();
  });

  it("shows yours | result | theirs with the branch names and the first conflict current", async () => {
    const { calls } = setup();

    expect(await screen.findByText("Conflict 1 of 2")).toBeInTheDocument();
    expect(calls).toEqual([{ cmd: "conflict_text", args: { id: 2, path: "src/a.cs" } }]);
    expect(screen.getByText("Yours · main")).toBeInTheDocument();
    expect(screen.getByText("Theirs · other")).toBeInTheDocument();
    expect(screen.getAllByText("Pick a side, or")).toHaveLength(2);
    expect(save()).toBeDisabled();
  });

  it("folds long unchanged runs, keeping 3 lines next to the conflict; a click unfolds", async () => {
    setup();
    await screen.findByText("Conflict 1 of 2");

    expect(screen.queryAllByText("top1")).toHaveLength(0);
    expect(screen.getAllByText("top8")).toHaveLength(3);
    await fireEvent.click(screen.getAllByRole("button", { name: "⋯ 7 unchanged lines" })[0]);

    expect(screen.getAllByText("top1")).toHaveLength(3);
  });

  it("opens a long unchanged run by steps", async () => {
    setup({ text: { finalNewline: true, chunks: [{ kind: "same", lines: long("top", 1000) }, TEXT.chunks[1]] } });
    await fireEvent.click((await screen.findAllByRole("button", { name: "⋯ 997 unchanged lines · Show 400" }))[1]);
    expect(screen.getAllByText("top400")).toHaveLength(3);
    expect(screen.queryByText("top401")).toBeNull();
    expect(screen.getAllByText("top1000")).toHaveLength(3);
    await fireEvent.click(screen.getAllByRole("button", { name: "⋯ 597 unchanged lines" })[0]);
    expect(screen.getAllByText("top999")).toHaveLength(3);
    expect(screen.queryByRole("button", { name: /unchanged lines/ })).toBeNull();
  });

  it("shows the first 400 lines of a huge conflict and says how many are hidden, but saves them all", async () => {
    const { onsave } = setup({
      text: { finalNewline: false, chunks: [{ kind: "conflict", yours: long("y", 900), base: [], theirs: long("t", 401) }] },
    });
    await screen.findByText("Conflict 1 of 1");
    expect(screen.getByText("y400")).toBeInTheDocument();
    expect(screen.queryByText("y401")).toBeNull();
    expect(screen.getByRole("button", { name: "⋯ 1 more line" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "⋯ 500 more lines · Show 400" }));
    expect(screen.getByText("y800")).toBeInTheDocument();
    expect(screen.getByText("t401")).toBeInTheDocument();

    await key({ key: "ArrowLeft", altKey: true });
    expect(screen.getAllByText("y800")).toHaveLength(2);
    expect(screen.queryByText("y801")).toBeNull();
    await key({ key: "Enter", ctrlKey: true });
    expect(onsave).toHaveBeenCalledWith(long("y", 900).join("\n"), "keep yours");
  });

  it("showing hidden lines leaves an open edit box alone", async () => {
    setup({ text: { finalNewline: true, chunks: [{ kind: "conflict", yours: long("y", 900), base: [], theirs: ["x".repeat(3000)] }] } });
    await screen.findByText("Conflict 1 of 1");
    await key({ key: "e" });
    for (const name of [/more lines/, "Show more"]) {
      // A press that isn't prevented moves the focus, which commits the edit.
      expect(await fireEvent.mouseDown(screen.getByRole("button", { name }))).toBe(false);
      await fireEvent.click(screen.getByRole("button", { name }));
    }
    expect(screen.getByLabelText("Edit result")).toBeInTheDocument();
    expect(screen.getByText("0 of 1 resolved")).toBeInTheDocument();
  });

  it("Alt+← / Alt+→ pick per hunk, move to the next open one, and Ctrl+Enter saves", async () => {
    const { onsave } = setup();
    await screen.findByText("Conflict 1 of 2");

    await key({ key: "ArrowRight", altKey: true });
    expect(screen.getByText("Conflict 2 of 2")).toBeInTheDocument();
    await key({ key: "ArrowLeft", altKey: true });
    expect(save()).toBeEnabled();
    await key({ key: "Enter", ctrlKey: true });

    expect(onsave).toHaveBeenCalledWith(`${long("top", 10).join("\n")}\nt1\nmid\ny2\n`, "1 yours, 1 theirs");
  });

  it("the arrow in a column takes that side for its hunk", async () => {
    const { onsave } = setup();
    await screen.findByText("Conflict 1 of 2");

    const arrows = screen.getAllByRole("button", { name: "Use theirs" });
    await fireEvent.click(arrows[0]);
    await fireEvent.click(arrows[1]);
    await fireEvent.click(save());

    expect(onsave).toHaveBeenCalledWith(`${long("top", 10).join("\n")}\nt1\nmid\n`, "keep theirs");
  });

  it("use both puts yours first; F7 / Shift+F7 move between hunks", async () => {
    const { onsave } = setup();
    await screen.findByText("Conflict 1 of 2");

    await key({ key: "F7" });
    expect(screen.getByText("Conflict 2 of 2")).toBeInTheDocument();
    await key({ key: "F7", shiftKey: true });
    expect(screen.getByText("Conflict 1 of 2")).toBeInTheDocument();
    await fireEvent.click(screen.getAllByRole("button", { name: "use both" })[0]);
    await key({ key: "ArrowDown", altKey: true });
    await fireEvent.click(save());

    expect(onsave).toHaveBeenCalledWith(`${long("top", 10).join("\n")}\ny1\nt1\nmid\ny2\n`, "use both");
  });

  it("E edits the hunk's result; Ctrl+Enter in the editor finishes it, Esc cancels", async () => {
    const { onsave } = setup();
    await screen.findByText("Conflict 1 of 2");

    await key({ key: "e" });
    const editor = screen.getByRole("textbox", { name: "Edit result" });
    expect(editor).toHaveValue("y1\nt1");
    await fireEvent.keyDown(editor, { key: "Escape" });
    expect(screen.queryByRole("textbox")).toBeNull();

    await key({ key: "e" });
    await fireEvent.input(screen.getByRole("textbox", { name: "Edit result" }), { target: { value: "merged by hand" } });
    await fireEvent.keyDown(screen.getByRole("textbox", { name: "Edit result" }), { key: "Enter", ctrlKey: true });
    expect(screen.getByText("Conflict 2 of 2")).toBeInTheDocument();
    await key({ key: "ArrowLeft", altKey: true });
    await fireEvent.click(save());

    expect(onsave).toHaveBeenCalledWith(`${long("top", 10).join("\n")}\nmerged by hand\nmid\ny2\n`, "1 yours, 1 edited");
  });

  it("keys typed in the editor don't pick", async () => {
    setup();
    await screen.findByText("Conflict 1 of 2");
    await key({ key: "e" });
    const editor = screen.getByRole("textbox", { name: "Edit result" });

    await fireEvent.keyDown(editor, { key: "ArrowRight", altKey: true });

    expect(screen.getByText("Conflict 1 of 2")).toBeInTheDocument();
  });

  it("shows the note it's given above the merge", async () => {
    setup({ note: "line 4: unexpected indentation" });
    await screen.findByText("Conflict 1 of 2");

    expect(screen.getByText("line 4: unexpected indentation")).toBeInTheDocument();
  });

  it("hands over to the side picker when Rust says the file can't merge as text", async () => {
    const { onunmergeable } = setup({
      text: () => {
        throw new Failure("t.bin is binary: pick a side", "notText");
      },
    });

    await vi.waitFor(() => expect(onunmergeable).toHaveBeenCalled());
    expect(onunmergeable.mock.calls[0][0]).toMatch(/\S/);
  });

  it("shows other errors", async () => {
    setup({
      text: () => {
        throw "index locked";
      },
    });

    expect(await screen.findByRole("alert")).toHaveTextContent("index locked");
  });

  it("marks one-sided deletions", async () => {
    setup();
    await screen.findByText("Conflict 1 of 2");
    const region = screen.getByRole("region", { name: "Merge src/a.cs" });

    expect(within(region).getByText("deleted these lines")).toBeInTheDocument();
  });

  it("ignores hotkeys while suspended", async () => {
    mockCommands({ conflict_text: () => TEXT });
    const onsave = vi.fn();
    render(TextMerge, {
      repoId: 2,
      path: "src/a.cs",
      revision: 0,
      yoursLabel: "main",
      theirsLabel: "other",
      suspended: true,
      onsave,
      onunmergeable: vi.fn(),
    });

    await screen.findByText("Conflict 1 of 2");
    await key({ key: "ArrowLeft", altKey: true });
    await key({ key: "ArrowDown", altKey: true });
    await key({ key: "ArrowRight", altKey: true });
    await key({ key: "Enter", ctrlKey: true });

    expect(onsave).not.toHaveBeenCalled();
    expect(screen.getAllByText("Pick a side, or")).toHaveLength(2);
    expect(save()).toBeDisabled();
  });

  it("resets picks and blocks saving the previous file while the next file loads", async () => {
    let resolveB!: (t: ConflictText) => void;
    mockCommands({
      conflict_text: ({ path }) => {
        if (path === "src/b.cs") {
          return new Promise<ConflictText>((r) => {
            resolveB = r;
          });
        }
        return TEXT;
      },
    });
    const onsave = vi.fn();
    const view = render(TextMerge, {
      repoId: 2,
      path: "src/a.cs",
      revision: 0,
      yoursLabel: "main",
      theirsLabel: "other",
      onsave,
      onunmergeable: vi.fn(),
    });

    await screen.findByText("Conflict 1 of 2");
    await key({ key: "ArrowLeft", altKey: true });
    await key({ key: "ArrowLeft", altKey: true });
    expect(save()).toBeEnabled();

    await view.rerender({ path: "src/b.cs" });
    expect(screen.queryByText("Conflict 1 of 2")).toBeNull();
    expect(screen.queryByRole("button", { name: /Save and mark resolved/ })).toBeNull();
    await key({ key: "Enter", ctrlKey: true });
    expect(onsave).not.toHaveBeenCalled();

    resolveB({
      finalNewline: true,
      chunks: [{ kind: "conflict", yours: ["yb"], base: [], theirs: ["tb"] }],
    });
    expect(await screen.findByText("Conflict 1 of 1")).toBeInTheDocument();
  });
});
