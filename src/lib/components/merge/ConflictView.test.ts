import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { MergeState, UnityInfo } from "$lib/api";
import { Failure } from "$lib/failure";
import { mockCommands } from "$lib/test/ipc";
import ConflictView from "./ConflictView.svelte";

const STATE: MergeState = {
  theirs: "other",
  message: "Merge branch 'other'",
  conflicts: [
    { path: "Ship.prefab", kind: "unityYaml", lfs: false, resolved: false },
    { path: "a.cs", kind: "code", lfs: false, resolved: false },
    { path: "t.png", kind: "binary", lfs: false, resolved: false },
  ],
};

function setup(merge: MergeState = STATE, sides = { key: "1", yours: { size: 10, lfs: false, hydrated: true }, theirs: null }) {
  const calls = mockCommands({
    conflict_text: ({ path }) => {
      if (path === "Ship.prefab") {
        throw new Failure("Ship.prefab is binary: pick a side", "notText");
      }
      return { finalNewline: true, chunks: [{ kind: "conflict", yours: ["y"], base: [], theirs: ["t"] }] };
    },
    conflict_sides: () => sides,
    unity_asset_info: () => ({ binary: false, classId: null, size: 10, objects: 1 }),
    unity_post_merge_check: () => [],
  });
  const onresolvewith = vi.fn(async () => true);
  const onresolveside = vi.fn(async () => true);
  const view = render(ConflictView, {
    repoId: 1,
    merge,
    revision: 0,
    branch: "main",
    message: "Merge branch 'other'",
    onresolvewith,
    onresolveside,
    oncommit: vi.fn(),
  });
  return { calls, onresolvewith, onresolveside, view };
}

describe("ConflictView", () => {
  it("groups the list by kind and opens the first open file", async () => {
    setup();
    const list = screen.getByRole("navigation", { name: "Conflicts" });

    expect(within(list).getAllByRole("listitem").map((l) => l.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "Unity YAML · by property1",
      "U Ship.prefab",
      "Code · line by line1",
      "U a.cs",
      "Binary · pick a side1",
      "U t.png",
    ]);
    expect(within(list).getByRole("button", { current: true })).toHaveTextContent("Ship.prefab");
    // A Unity file git can't merge as text falls back to picking a side.
    expect(await screen.findByRole("region", { name: "Pick a side for Ship.prefab" })).toBeInTheDocument();
  });

  it("a deleted side offers keeping the deletion", async () => {
    setup();
    await fireEvent.click(screen.getByRole("button", { name: /t\.png/ }));
    const pick = await screen.findByRole("region", { name: "Pick a side for t.png" });

    expect(await within(pick).findByText("Deleted on this side")).toBeInTheDocument();
    expect(within(pick).getByRole("button", { name: /Keep it deleted/ })).toBeInTheDocument();
  });

  it("after a pick, moves to the next open file", async () => {
    const { onresolveside, view } = setup();
    await fireEvent.click(screen.getByRole("button", { name: /t\.png/ }));
    await screen.findByRole("region", { name: "Pick a side for t.png" });
    await screen.findByText("10 B");

    await fireEvent.keyDown(window, { key: "1" });
    expect(onresolveside).toHaveBeenCalledWith("t.png", "yours");
    await view.rerender({
      merge: { ...STATE, conflicts: STATE.conflicts.map((c) => (c.path === "t.png" ? { ...c, resolved: true } : c)) },
    });

    expect(await screen.findByRole("region", { name: "Pick a side for Ship.prefab" })).toBeInTheDocument();
  });

  it("keeps the picks of a file left and come back to, until the next stop", async () => {
    const { view } = setup();
    const open = (name: RegExp) => fireEvent.click(screen.getByRole("button", { name }));
    const saveButton = () => screen.findByRole("button", { name: /Save and mark resolved/ });
    await open(/a\.cs/);
    await screen.findByText("Conflict 1 of 1");
    await fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
    expect(await saveButton()).toBeEnabled();

    await open(/t\.png/);
    await screen.findByRole("region", { name: "Pick a side for t.png" });
    await open(/a\.cs/);
    expect(await saveButton()).toBeEnabled();

    await view.rerender({ stop: "step 2" });
    await open(/a\.cs/);
    expect(await saveButton()).toBeDisabled();
  });

  it("stays on the file opened while a pick was being saved", async () => {
    const { onresolveside } = setup();
    let saved!: (ok: boolean) => void;
    onresolveside.mockImplementation(() => new Promise<boolean>((r) => (saved = r)));
    await fireEvent.click(screen.getByRole("button", { name: /t\.png/ }));
    await screen.findByText("10 B");
    await fireEvent.keyDown(window, { key: "1" });
    await fireEvent.click(screen.getByRole("button", { name: /a\.cs/ }));
    saved(true);
    await new Promise((r) => setTimeout(r));
    expect(screen.getByRole("region", { name: "Merge a.cs" })).toBeInTheDocument();
  });

  it("a resolved file says how, and Next conflict moves on", async () => {
    setup({ ...STATE, conflicts: STATE.conflicts.map((c) => (c.path === "a.cs" ? { ...c, resolved: true, how: "use both" } : c)) });
    await fireEvent.click(screen.getByRole("button", { name: /a\.cs/ }));

    expect(screen.getByText("Resolved: use both")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Next conflict" }));
    expect(await screen.findByRole("region", { name: "Pick a side for t.png" })).toBeInTheDocument();
  });

  it("with everything resolved, shows the summary and its message", async () => {
    setup({ ...STATE, conflicts: STATE.conflicts.map((c) => ({ ...c, resolved: true })) });

    const summary = screen.getByRole("region", { name: "Merge summary" });
    expect(within(summary).getByText("3 files resolved")).toBeInTheDocument();
    expect(within(summary).getByRole("textbox", { name: "Merge commit message" })).toHaveValue("Merge branch 'other'");
  });

  it("a Unity file that can't merge by property opens as text and says why", async () => {
    mockCommands({
      property_merge: () => {
        throw "can't merge yours by property: line 4: unexpected indentation";
      },
      conflict_text: () => ({ finalNewline: true, chunks: [{ kind: "conflict", yours: ["y"], base: [], theirs: ["t"] }] }),
    });
    render(ConflictView, {
      repoId: 1,
      merge: STATE,
      revision: 0,
      branch: "main",
      message: "",
      unityInfo: { isUnity: true, smartMergeConfigured: false } as UnityInfo,
      onresolvewith: vi.fn(async () => true),
      onresolveside: vi.fn(async () => true),
      onresolveunity: vi.fn(async () => true),
      onsetupSmartMerge: vi.fn(),
      oncommit: vi.fn(),
    });

    const merge = await screen.findByRole("region", { name: "Merge Ship.prefab" });
    expect(within(merge).getByRole("status")).toHaveTextContent("line 4: unexpected indentation");
    expect(within(merge).getByRole("radio", { name: "Text" })).toBeChecked();
    expect(within(merge).getByRole("radio", { name: "By property" })).toBeDisabled();
    expect(within(merge).getByRole("button", { name: "Set up Smart Merge…" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /a\.cs/ }));
    expect(await screen.findByRole("region", { name: "Merge a.cs" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Set up Smart Merge…" })).toBeNull();
  });

  it("says when the post-merge check couldn't run", async () => {
    mockCommands({
      unity_post_merge_check: () => {
        throw "Ship.prefab: access denied";
      },
    });
    render(ConflictView, {
      repoId: 1,
      merge: { ...STATE, conflicts: STATE.conflicts.map((c) => ({ ...c, resolved: true })) },
      revision: 0,
      branch: "main",
      message: "",
      onresolvewith: vi.fn(async () => true),
      onresolveside: vi.fn(async () => true),
      oncommit: vi.fn(),
    });

    expect(await screen.findByRole("alert")).toHaveTextContent("The post-merge check couldn't run: Ship.prefab: access denied");
  });

  it("renders duplicate post-merge integrity issues without duplicate key errors", async () => {
    mockCommands({
      unity_post_merge_check: () => [
        { kind: "duplicateFileId", path: "Ship.prefab", fileId: "42", detail: "Duplicate fileID 42" },
        { kind: "duplicateFileId", path: "Ship.prefab", fileId: "42", detail: "Duplicate fileID 42" },
      ],
    });
    render(ConflictView, {
      repoId: 1,
      merge: { ...STATE, conflicts: STATE.conflicts.map((c) => ({ ...c, resolved: true })) },
      revision: 0,
      branch: "main",
      message: "Merge branch 'other'",
      onresolvewith: vi.fn(async () => true),
      onresolveside: vi.fn(async () => true),
      oncommit: vi.fn(),
    });

    const postCheck = await screen.findByRole("region", { name: "Post-merge Unity check" });
    expect(within(postCheck).getAllByRole("listitem")).toHaveLength(2);
  });
});
