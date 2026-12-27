import { describe, expect, it, vi } from "vitest";
import type { LibraryRepo } from "$lib/api";
import { OpenTabs } from "./openTabs.svelte";

function opened(...paths: string[]) {
  const save = vi.fn();
  const tabs = new OpenTabs(() => [], save);
  for (const path of paths) {
    tabs.open(path);
  }
  save.mockClear();
  return { tabs, save };
}

const paths = (tabs: OpenTabs) => tabs.list.map((t) => t.path);

describe("OpenTabs", () => {
  it("opens a repo once, however its path is written", () => {
    const { tabs, save } = opened("C:/work/boat", "C:/work/kart");
    tabs.open("c:\\Work\\Boat\\");
    expect(paths(tabs)).toEqual(["C:/work/boat", "C:/work/kart"]);
    expect(tabs.activePath).toBe("C:/work/boat");
    expect(save).toHaveBeenCalledOnce();
  });

  it("names a tab after its Library repo", () => {
    const repo = { path: "C:/work/boat", name: "Boat attack", cached: { dirtyCount: 3, locksHeld: 1 } } as LibraryRepo;
    const tabs = new OpenTabs(
      () => [repo],
      () => {},
    );
    tabs.open("C:/work/boat");
    expect(tabs.list).toEqual([{ path: "C:/work/boat", name: "Boat attack", dirtyCount: 3, locksHeld: 1 }]);
  });

  it("shows the neighbour of a closed tab, and the Library after the last", () => {
    const { tabs } = opened("C:/a", "C:/b", "C:/c");
    tabs.select("C:/b");
    tabs.close("C:/b");
    expect(tabs.activePath).toBe("C:/c");
    tabs.close("C:/c");
    expect(tabs.activePath).toBe("C:/a");
    tabs.close("C:/a");
    expect(tabs.activePath).toBeNull();
  });

  it("keeps the shown tab when another closes", () => {
    const { tabs } = opened("C:/a", "C:/b");
    tabs.mounted.add("c:/a");
    tabs.close("C:/a");
    expect(tabs.activePath).toBe("C:/b");
    expect(tabs.mounted.size).toBe(0);
  });

  it("goes back to the tab shown before when a repo can't open", () => {
    const { tabs } = opened("C:/a", "C:/b");
    tabs.select("C:/a");
    tabs.open("C:/broken");
    tabs.drop("C:/broken");
    expect(tabs.activePath).toBe("C:/a");
    expect(paths(tabs)).toEqual(["C:/a", "C:/b"]);
  });

  it("cycles through the Library and every tab, both ways", () => {
    const { tabs } = opened("C:/a", "C:/b");
    tabs.cycle(1);
    expect(tabs.activePath).toBeNull();
    tabs.cycle(1);
    expect(tabs.activePath).toBe("C:/a");
    tabs.cycle(-1);
    tabs.cycle(-1);
    expect(tabs.activePath).toBe("C:/b");
  });

  it("restores saved tabs without saving, the first one shown if the active one is gone", () => {
    const { tabs, save } = opened();
    tabs.restore({ openPaths: ["C:/a", "C:/b"], activePath: "C:/gone" });
    expect(tabs.activePath).toBe("C:/a");
    tabs.restore({ openPaths: ["C:/a", "C:/b"], activePath: "C:/b" });
    expect(tabs.activePath).toBe("C:/b");
    expect(save).not.toHaveBeenCalled();
  });

  describe("restored tabs behind the shown one", () => {
    /** a, b, c and d restored with b shown, as the page mounts it. */
    function restored() {
      const { tabs } = opened();
      tabs.restore({ openPaths: ["C:/a", "C:/b", "C:/c", "C:/d"], activePath: "C:/b" });
      tabs.mounted.add("c:/b");
      return tabs;
    }

    it("open one at a time, once the shown one is read", () => {
      const tabs = restored();
      expect([...tabs.mounted]).toEqual(["c:/b"]);
      tabs.settled("C:/b");
      expect([...tabs.mounted]).toEqual(["c:/b", "c:/a"]);
      tabs.settled("C:/b");
      expect(tabs.mounted.size).toBe(2);
      tabs.settled("C:/a");
      tabs.settled("C:/c");
      tabs.settled("C:/d");
      expect([...tabs.mounted]).toEqual(["c:/b", "c:/a", "c:/c", "c:/d"]);
    });

    it("skip those shown or closed meanwhile", () => {
      const tabs = restored();
      tabs.close("C:/a");
      tabs.mounted.add("c:/c");
      tabs.settled("C:/b");
      expect([...tabs.mounted]).toEqual(["c:/b", "c:/c", "c:/d"]);
    });

    it("go on when the one opening is closed or can't open", () => {
      const tabs = restored();
      tabs.close("C:/b");
      expect([...tabs.mounted]).toEqual(["c:/a"]);
      tabs.unload("C:/a");
      expect([...tabs.mounted]).toEqual(["c:/c"]);
      expect(tabs.has("C:/a")).toBe(true);
    });
  });

  it("makes no new list when the change count stays the same", () => {
    const { tabs } = opened("C:/a");
    tabs.setDirty("C:/a", 2);
    const list = tabs.list;
    tabs.setDirty("C:/a", 2);
    expect(tabs.list).toBe(list);
    expect(tabs.list[0].dirtyCount).toBe(2);
  });
});
