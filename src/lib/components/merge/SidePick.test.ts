import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import { font } from "$lib/test/font";
import { mockCommands } from "$lib/test/ipc";
import { mountLive } from "$lib/test/liveProps.svelte";
import SidePick from "./SidePick.svelte";

describe("SidePick merge by property offer (R9)", () => {
  const path = "Assets/Boat.controller";
  const sides = () => ({
    key: "1",
    yours: { size: 900, lfs: true, oid: "aa".repeat(32), hydrated: true },
    theirs: { size: 910, lfs: true, oid: "bb".repeat(32), hydrated: true },
  });
  const show = (onmergebyproperty = vi.fn()) => {
    render(SidePick, {
      repoId: 1,
      path,
      revision: 0,
      yoursLabel: "main",
      theirsLabel: "lighting",
      onpick: vi.fn(),
      onmergebyproperty,
    });
    return onmergebyproperty;
  };

  it("counts the changes and opens the review on M", async () => {
    mockCommands({
      conflict_sides: sides,
      property_merge_offer: () => ({ kind: "ready", yours: 3, theirs: 1, clashes: 2, objects: 1 }),
    });
    const open = show();
    expect(await screen.findByText("3 only main")).toBeInTheDocument();
    expect(screen.getByText("1 only lighting")).toBeInTheDocument();
    expect(screen.getByText("2 conflicts")).toBeInTheDocument();
    expect(screen.getByText("1 object added or deleted")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "m" });
    expect(open).toHaveBeenCalledTimes(1);
    await fireEvent.click(screen.getByRole("button", { name: /Merge by property/ }));
    expect(open).toHaveBeenCalledTimes(2);
  });

  it("fetches the versions it needs, then counts", async () => {
    let fetched = false;
    const calls = mockCommands({
      conflict_sides: sides,
      property_merge_offer: () =>
        fetched
          ? { kind: "ready", yours: 1, theirs: 1, clashes: 0, objects: 0 }
          : { kind: "needsFetch", missing: [{ side: "theirs", oid: "cc".repeat(32), size: 2048 }] },
      lfs_fetch_object: () => {
        fetched = true;
        return true;
      },
    });
    const open = show();
    expect(await screen.findByText(/requires lighting \(LFS, not downloaded\)/)).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "m" });
    expect(open).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: /^Fetch it \(/ }));
    expect(calls.find((c) => c.cmd === "lfs_fetch_object")?.args).toEqual({
      id: 1,
      oid: "cc".repeat(32),
      size: 2048,
      path,
    });
    expect(await screen.findByText("1 only main")).toBeInTheDocument();
  });

  it("a status read during the fetch leaves the view as it is, and the button comes back", async () => {
    let land = () => {};
    const calls = mockCommands({
      conflict_sides: sides,
      property_merge_offer: () => ({ kind: "needsFetch", missing: [{ side: "theirs", oid: "cc".repeat(32), size: 2048 }] }),
      lfs_fetch_object: () => new Promise((_, reject) => (land = () => reject("offline"))),
    });
    const view = mountLive(SidePick, {
      repoId: 1,
      path,
      revision: 0,
      yoursLabel: "main",
      theirsLabel: "lighting",
      onpick: vi.fn(),
      onmergebyproperty: vi.fn(),
    });
    await fireEvent.click(await screen.findByRole("button", { name: /^Fetch it \(/ }));
    view.props.revision = 1;
    await waitFor(() => expect(calls.filter((c) => c.cmd === "conflict_sides")).toHaveLength(2));
    expect(screen.getByRole("button", { name: "Fetching…" })).toBeDisabled();
    expect(calls.filter((c) => c.cmd === "property_merge_offer"), "nothing to count again").toHaveLength(1);
    land();
    expect(await screen.findByText("offline")).toBeInTheDocument();
    view.destroy();
  });

  it("says why it can't", async () => {
    mockCommands({
      conflict_sides: sides,
      property_merge_offer: () => ({ kind: "unavailable", reason: "lighting is saved as binary" }),
    });
    show();
    expect(await screen.findByText("Can't merge by property: lighting is saved as binary.")).toBeInTheDocument();
  });
});

describe("SidePick", () => {
  it("embeds ImageDiff with LFS metadata, lock badge, size delta, and refreshes on Fetch", async () => {
    const oidYours = "aa".repeat(32);
    const oidTheirs = "bb".repeat(32);
    let theirsHydrated = false;
    const calls = mockCommands({
      conflict_sides: () => ({
        key: "1",
        yours: { size: 1024, lfs: true, oid: oidYours, hydrated: true },
        theirs: { size: 30 * 1024 * 1024, lfs: true, oid: oidTheirs, hydrated: theirsHydrated },
      }),
      lfs_fetch_object: () => {
        theirsHydrated = true;
        return true;
      },
    });
    const onpick = vi.fn();

    render(SidePick, {
      repoId: 4,
      path: "Art/Hero_D.dds",
      revision: 2,
      yoursLabel: "main",
      theirsLabel: "feature/art",
      lock: { id: "9", path: "Art/Hero_D.dds", owner: "Ada", lockedAt: "2026-11-23T12:00:00Z", ours: false },
      onpick,
    });

    const region = await screen.findByRole("region", { name: "Pick a side for Art/Hero_D.dds" });
    expect(await screen.findByRole("region", { name: "Image diff" })).toBeInTheDocument();
    expect(region).toHaveTextContent("Locked by Ada");
    expect(region).toHaveTextContent("LFS binary");

    const fetchButtons = await screen.findAllByRole("button", { name: "Fetch LFS object (30 MB)" });
    await fireEvent.click(fetchButtons[0]);

    expect(calls.find((c) => c.cmd === "lfs_fetch_object")?.args).toEqual({
      id: 4,
      oid: oidTheirs,
      size: 30 * 1024 * 1024,
      path: "Art/Hero_D.dds",
    });
    await waitFor(() => expect(screen.queryAllByRole("button", { name: /Fetch LFS object/ })).toHaveLength(0));

    await fireEvent.keyDown(window, { key: "2" });
    expect(onpick).toHaveBeenCalledWith("theirs");
  });

  it("a status read during a side's download keeps it shown as downloading, then says why it failed", async () => {
    let fail = () => {};
    const calls = mockCommands({
      conflict_sides: () => ({
        key: "1",
        yours: { size: 2048, lfs: false, hydrated: true },
        theirs: { size: 3072, lfs: true, oid: "bb".repeat(32), hydrated: false },
      }),
      lfs_fetch_object: () => new Promise((_, reject) => (fail = () => reject("offline"))),
    });
    const view = mountLive(SidePick, { repoId: 4, path: "Data/save.bin", revision: 1, yoursLabel: "main", theirsLabel: "feature/ui", onpick: vi.fn() });
    await fireEvent.click(await screen.findByRole("button", { name: /Fetch LFS object/ }));
    expect(await screen.findByRole("button", { name: /Fetching/ })).toBeDisabled();
    view.props.revision = 2;
    await waitFor(() => expect(calls.filter((c) => c.cmd === "conflict_sides")).toHaveLength(2));
    expect(screen.getByRole("button", { name: /Fetching/ })).toBeDisabled();
    fail();
    expect(await screen.findByText(/offline/)).toBeInTheDocument();
    view.destroy();
  });

  const pickOf = (path: string, theirs: { size: number; lfs: boolean; hydrated: boolean } | null = { size: 3072, lfs: false, hydrated: true }) => {
    mockCommands({ conflict_sides: () => ({ key: "1", yours: { size: 2048, lfs: false, hydrated: true }, theirs }) });
    const onpick = vi.fn();
    render(SidePick, { repoId: 4, path, revision: 1, yoursLabel: "main", theirsLabel: "feature/ui", lock: null, onpick });
    return onpick;
  };

  it("picks a picture from its own caption, whatever the compare mode", async () => {
    const onpick = pickOf("Art/Hero.png");
    const keep = await screen.findAllByRole("button", { name: /Keep this version/ });
    expect(keep.map((b) => b.closest("figure")?.querySelector(".caption")?.textContent)).toEqual([
      expect.stringContaining("main"),
      expect.stringContaining("feature/ui"),
    ]);
    await fireEvent.click(keep[1]);
    expect(onpick).toHaveBeenLastCalledWith("theirs");
    expect(document.querySelector(".cards")).toBeNull();
  });

  it("keeps two cards for a file without a preview", async () => {
    const onpick = pickOf("Data/save.bin");
    const keep = await screen.findAllByRole("button", { name: /Keep this version/ });
    expect(keep.map((b) => !!b.closest(".cards"))).toEqual([true, true]);
    expect(screen.getByText("3.0 KB")).toBeInTheDocument();
    await fireEvent.click(keep[0]);
    expect(onpick).toHaveBeenLastCalledWith("yours");
  });

  it("offers the deletion on a card when one side deleted a picture", async () => {
    const onpick = pickOf("Art/Hero.png", null);
    expect(await screen.findByText("Deleted on this side")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /Keep this version/ })).toHaveLength(1);
    await fireEvent.click(screen.getByRole("button", { name: /Keep deletion/ }));
    expect(onpick).toHaveBeenLastCalledWith("theirs");
  });

  it("puts each side's size and button over a file with a viewer", async () => {
    mockCommands({
      conflict_sides: () => ({ key: "1", yours: { size: 2048, lfs: false, hydrated: true }, theirs: { size: 3072, lfs: false, hydrated: true } }),
      font_info: () => font({ A: 1 }),
    });
    vi.stubGlobal(
      "FontFace",
      class {
        load = () => Promise.resolve(this);
      },
    );
    Object.defineProperty(document, "fonts", { configurable: true, value: { add: vi.fn(), delete: vi.fn() } });
    const onpick = vi.fn();
    render(SidePick, { repoId: 4, path: "UI/Harbour.ttf", revision: 1, yoursLabel: "main", theirsLabel: "feature/ui", lock: null, onpick });
    const keep = await screen.findAllByRole("button", { name: /Keep this version/ });
    expect(keep.map((b) => b.closest(".head")?.textContent)).toEqual([expect.stringContaining("2.0 KB"), expect.stringContaining("3.0 KB")]);
    expect(document.querySelector(".cards")).toBeNull();
    await fireEvent.click(keep[1]);
    expect(onpick).toHaveBeenLastCalledWith("theirs");
  });

  it("shows the side that is left alone when the other deleted the file", async () => {
    vi.stubGlobal(
      "FontFace",
      class {
        load = () => Promise.resolve(this);
      },
    );
    Object.defineProperty(document, "fonts", { configurable: true, value: { add: vi.fn(), delete: vi.fn() } });
    const calls = mockCommands({
      conflict_sides: () => ({ key: "1", yours: { size: 2048, lfs: false, hydrated: true }, theirs: null }),
      font_info: () => font({ A: 1 }),
    });
    render(SidePick, {
      repoId: 4,
      path: "UI/Harbour.ttf",
      revision: 1,
      yoursLabel: "main",
      theirsLabel: "feature/ui",
      lock: null,
      onpick: vi.fn(),
    });
    expect(await screen.findByText("2 glyphs")).toBeInTheDocument();
    const versions = calls.filter((c) => c.cmd === "font_info").map((c) => (c.args as { version: unknown }).version);
    expect(versions).toEqual(["yours"]);
  });
});
