import { describe, expect, it, vi } from "vitest";
import type { MergeRow, PropertyMerge } from "$lib/api";
import { mergeRow } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import { HeldPicks, type PropertyPicks } from "./heldPicks";
import { PropertyTable } from "./propertyTable.svelte";

const clash = (id: string, over: Partial<MergeRow> = {}) =>
  mergeRow({ id, source: "clash", yours: "1", theirs: "2", yoursRaw: " 1", theirsRaw: " 2", ...over });
const taken = (id: string) => mergeRow({ id, source: "theirs", yours: "0", theirs: "4", theirsRaw: " 4" });
const mergeOf = (rows: MergeRow[], path = "A/Level.unity"): PropertyMerge => ({ path, yours: 0, theirs: 0, clashes: 0, objects: 0, rows });

async function setup(rows: MergeRow[], held: PropertyPicks = new HeldPicks()) {
  let merge = mergeOf(rows);
  const calls = mockCommands({
    property_merge: () => merge,
    property_merge_validate: () => ({ unresolved: 0, issues: [] }),
  });
  const table = new PropertyTable({ repoId: 1, path: merge.path, held }, (_label, run) => run());
  const load = async (next = merge) => {
    merge = next;
    table.load(vi.fn());
    await vi.waitFor(() => expect(table.merge?.rows.map((r) => r.id)).toEqual(next.rows.map((r) => r.id)));
  };
  await load();
  return { table, calls, load, held };
}

describe("PropertyTable", () => {
  it("goes to the next clash without a pick, and counts what the result keeps", async () => {
    const { table } = await setup([clash("a"), clash("b"), taken("c")]);
    expect(table.left).toBe(2);
    table.choose(table.rows[0], "yours");
    expect(table.currentId).toBe("b");
    table.choose(table.rows[1], "theirs");
    expect(table.currentId).toBe("b");
    expect(table.left).toBe(0);
    expect(table.kept).toEqual({ yours: 1, theirs: 2, edited: 0 });
  });

  it("stays on the rows the filter shows when it goes to the next clash", async () => {
    const { table } = await setup([clash("a", { kind: "object" }), clash("b"), clash("c", { kind: "object" })]);
    table.filter = "objects";
    table.choose(table.rows[0], "yours");
    expect(table.current?.id).toBe("c");
    table.choose(table.rows[2], "yours");
    expect(table.current?.id).toBe("c");
  });

  it("keeps a typed value when left, and only closes an untouched box", async () => {
    const { table } = await setup([taken("c")]);
    table.startEdit(table.rows[0]);
    expect(table.editing?.value).toBe("4");
    table.leaveEdit();
    expect(table.picks.size).toBe(0);
    table.startEdit(table.rows[0]);
    table.editing!.value = "5";
    table.leaveEdit();
    expect(table.editing).toBeNull();
    expect(table.picks.get("c")).toEqual({ custom: "5" });
  });

  it("drops the picks of rows that changed or went when the file is read again", async () => {
    const { table, load, held } = await setup([clash("a"), clash("b"), clash("c")]);
    table.pickAll("yours");
    await load(mergeOf([clash("a"), clash("b", { theirs: "9" })]));
    expect([...held.picks.keys()]).toEqual(["a"]);
  });

  it("shows clashes in steps, always down to the current one", async () => {
    const { table } = await setup(Array.from({ length: 450 }, (_, i) => clash(`r${i}`)));
    expect([table.clashes.length, table.clashesHidden]).toEqual([200, 250]);
    table.currentId = "r300";
    expect(table.clashes.length).toBe(301);
    table.showMoreClashes();
    expect(table.clashes.length).toBe(400);
  });

  it("shows the next step of clashes when the last one shown gets its pick", async () => {
    const { table } = await setup(Array.from({ length: 450 }, (_, i) => clash(`r${i}`)));
    table.choose(table.rows[199], "yours");
    expect(table.current?.id).toBe("r200");
    expect(table.clashes.length).toBe(400);
  });

  it("shows one-sided rows in steps, counting them all in the result", async () => {
    const { table } = await setup(Array.from({ length: 900 }, (_, i) => taken(`r${i}`)));
    expect([table.oneSided.length, table.oneSidedCount]).toEqual([400, 900]);
    table.showMoreOneSided();
    expect(table.oneSided.length).toBe(800);
    table.showMoreOneSided();
    expect(table.oneSided.length).toBe(900);
    expect(table.kept.theirs).toBe(900);
  });

  it("stays inside the list at both ends", async () => {
    const { table } = await setup([clash("a"), taken("c")]);
    expect(table.move(-1)).toBe("a");
    expect(table.move(1)).toBe("c");
    expect(table.move(1)).toBe("c");
    table.filter = "clashes";
    expect(table.move(1)).toBe("a");
  });

  it("checks the result only once every clash has a pick", async () => {
    vi.useFakeTimers();
    const { table, calls } = await setup([clash("a")]);
    const checks = () => calls.filter((c) => c.cmd === "property_merge_validate").length;
    expect(table.checkResult()).toBeUndefined();
    table.pickAll("theirs");
    table.checkResult()!();
    await vi.advanceTimersByTimeAsync(300);
    expect(checks()).toBe(0);
    table.checkResult();
    await vi.advanceTimersByTimeAsync(300);
    expect(checks()).toBe(1);
    expect(table.check).toEqual({ unresolved: 0, issues: [] });
  });
});
