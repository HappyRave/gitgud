import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpEntry } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { fakeRepoTab, type FakeTabParts } from "$lib/test/repoTab.svelte";
import OpLogPanel from "./OpLogPanel.svelte";

const at = (h: number, m: number) => new Date(2026, 10, 22, h, m).getTime() / 1000;

const ENTRIES: OpEntry[] = [
  { id: 4, time: at(13, 29), action: "Redone later", undone: true, paths: [], movedHead: false },
  { id: 3, time: at(13, 24), action: "Discard Engine.cs", undone: false, paths: ["Engine.cs"], movedHead: false },
  { id: 2, time: at(13, 21), action: 'Commit "Hunk A only"', undone: false, paths: [], movedHead: true },
  { id: 1, time: at(13, 20), action: "Stage hunk in Engine.cs", undone: false, paths: [], movedHead: false },
];

function show(parts: FakeTabParts = {}, onclose?: () => void) {
  const { tab, context } = fakeRepoTab({ ...parts, session: { id: 2, ...parts.session } });
  render(OpLogPanel, { props: { onclose }, context });
  return tab;
}

function setup(entries = ENTRIES) {
  const calls = mockCommands({ op_log: () => entries });
  const { commands, actions } = show();
  return { calls, onundo: commands.runUndo, onrestoreto: actions.restoreToEntry, onrestorefiles: actions.restoreEntryFiles };
}

const rows = () => within(screen.getByRole("list", { name: "Actions" })).getAllByRole("listitem");

describe("OpLogPanel", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"], now: at(14, 0) * 1000 });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("puts a heading over each day", async () => {
    const DAY = 86_400;
    setup([ENTRIES[1], { ...ENTRIES[2], time: at(13, 21) - DAY }, { ...ENTRIES[3], time: at(13, 20) - DAY }]);
    await screen.findByText("Discard Engine.cs");

    const list = screen.getByRole("list", { name: "Actions" });
    expect([...list.children].map((li) => (li.className.includes("day") ? li.textContent : "·"))).toEqual(["Today", "·", "Yesterday", "·", "·"]);
    await fireEvent.click(within(rows()[2]).getByRole("button", { name: /Stage hunk/ }));
    expect(screen.getByRole("button", { name: "Restore whole repo to Yesterday 13:20" })).toBeInTheDocument();
  });

  it("lists every action newest first with its time", async () => {
    const { calls } = setup();

    await screen.findByText("Discard Engine.cs");
    expect(rows().map((r) => r.querySelector(".tm")!.textContent + " " + r.querySelector(".t")!.textContent)).toEqual([
      "13:29 Redone later",
      "13:24 Discard Engine.cs",
      '13:21 Commit "Hunk A only"',
      "13:20 Stage hunk in Engine.cs",
    ]);
    expect(calls).toEqual([{ cmd: "op_log", args: { id: 2 } }]);
  });

  it("offers Undo on the newest live entry and Restore on older ones; undone ones are marked", async () => {
    const { onundo, onrestoreto } = setup();
    await screen.findByText("Discard Engine.cs");

    expect(rows()[0]).toHaveClass("undone");
    expect(within(rows()[0]).getByText("undone")).toBeInTheDocument();
    await fireEvent.click(within(rows()[1]).getByRole("button", { name: "Undo" }));
    await fireEvent.click(within(rows()[3]).getByRole("button", { name: "Restore" }));

    expect(onundo).toHaveBeenCalled();
    expect(onrestoreto).toHaveBeenCalledWith(ENTRIES[3]);
  });

  it("a selected discard shows its snapshot and both restores", async () => {
    const { onrestorefiles, onrestoreto } = setup();
    await fireEvent.click(await screen.findByRole("button", { name: /Discard Engine\.cs/ }));

    const card = screen.getByLabelText("Entry 13:24");
    expect(card).toHaveTextContent("Snapshot before: Engine.cs");
    await fireEvent.click(within(card).getByRole("button", { name: "Restore these files" }));
    await fireEvent.click(within(card).getByRole("button", { name: "Restore whole repo to 13:24" }));

    expect(onrestorefiles).toHaveBeenCalledWith(ENTRIES[1]);
    expect(onrestoreto).toHaveBeenCalledWith(ENTRIES[1]);
  });

  it("a non-destructive entry offers only the whole-repo restore", async () => {
    setup();
    await fireEvent.click(await screen.findByRole("button", { name: /Commit "Hunk A only"/ }));

    const card = screen.getByLabelText("Entry 13:21");
    expect(within(card).getAllByRole("button").map((b) => b.textContent)).toEqual(["Restore whole repo to 13:21"]);
  });

  it("shows two reflog moves made on one commit in the same second, as a rebase leaves", async () => {
    mockCommands({ op_log: () => [] });
    const move = { id: "c7f7d4c0", shortId: "c7f7d4c", selector: "HEAD@{1797329606}", time: 1797329606 };
    show({
      extras: {
        reflogEntries: [
          { ...move, action: "rebase (finish): returning to refs/heads/main" },
          { ...move, action: "rebase (pick): Tune the jump" },
        ],
      },
    });

    expect(within(screen.getByRole("list", { name: "Git reflog", hidden: true })).getAllByRole("listitem", { hidden: true })).toHaveLength(2);
  });

  it("says when there is nothing yet", async () => {
    setup([]);
    expect(await screen.findByText(/Nothing yet/)).toBeInTheDocument();
  });

  it("reloads when the revision moves", async () => {
    let list = ENTRIES.slice(1);
    mockCommands({ op_log: () => list });
    const { session } = show();
    await screen.findByText("Discard Engine.cs");

    list = [{ id: 5, time: at(14, 0), action: "Stage a.txt", undone: false, paths: [], movedHead: false }, ...list];
    session.revision = 1;

    expect(await screen.findByText("Stage a.txt")).toBeInTheDocument();
  });

  it("disables restores while busy", async () => {
    mockCommands({ op_log: () => ENTRIES });
    show({ session: { busy: true } });
    await screen.findByText("Discard Engine.cs");

    expect(screen.getByRole("button", { name: "Undo" })).toBeDisabled();
    expect(screen.getAllByRole("button", { name: "Restore" }).every((b) => (b as HTMLButtonElement).disabled)).toBe(true);
  });

  it("shows reclaimable storage on the prune button, which prunes", async () => {
    mockCommands({ op_log: () => ENTRIES });
    const { actions } = show({ extras: { opStats: { entryCount: 12, totalBytes: 8192, prunableCount: 5, reclaimableBytes: 3584 } } });
    await screen.findByText("Discard Engine.cs");

    expect(screen.getByRole("region", { name: "Op log" })).toHaveTextContent("12 entries · 8.0 KB");
    const btn = screen.getByRole("button", { name: "Prune old (5 · 3.5 KB)" });
    await fireEvent.click(btn);
    expect(actions.pruneOpLog).toHaveBeenCalledTimes(1);
  });

  it("renders a Close button when onclose is provided", async () => {
    mockCommands({ op_log: () => ENTRIES });
    const onclose = vi.fn();
    show({}, onclose);
    await screen.findByText("Discard Engine.cs");

    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));
    expect(onclose).toHaveBeenCalledTimes(1);
  });
});
