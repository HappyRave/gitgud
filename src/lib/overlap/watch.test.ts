import { describe, expect, it } from "vitest";
import type { NewsOf, OverlapFile } from "$lib/api";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { mockCommands } from "$lib/test/ipc";

const file = (path: string, newestCommit = "c1"): OverlapFile => ({
  path,
  risk: "wontMerge",
  on: "origin/main",
  trunk: false,
  authors: ["Ana"],
  commits: 1,
  newest: 0,
  newestCommit,
  dirty: true,
});
const news = (files: OverlapFile[], fresh: OverlapFile[] = []): NewsOf<"overlap"> => ({
  id: 1,
  kind: "overlap",
  overlap: { against: ["origin/main"], files },
  fresh,
});

describe("OverlapWatch", () => {
  it("shows the fresh heads-ups first, keeps one while its file still overlaps, and drops the dismissed", () => {
    mockCommands({ notify: () => null });
    const watch = new OverlapWatch();
    const [a, b] = [file("a.png"), file("b.png")];

    watch.take(news([a], [a]), "C:/work/repo");
    watch.take(news([a, b], [b]), "C:/work/repo");
    expect(watch.radar?.files).toHaveLength(2);
    expect(watch.headsUp).toEqual([b, a]);

    const newer = file("a.png", "c2");
    watch.take(news([newer, b]), "C:/work/repo");
    expect(watch.headsUp).toEqual([b]);

    watch.dismiss();
    watch.take(news([newer, b]), "C:/work/repo");
    expect(watch.headsUp).toEqual([]);
    watch.take({ ...news([]), overlap: null }, "C:/work/repo");
    expect(watch.radar).toBeNull();
  });
});
