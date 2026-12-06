import { describe, expect, it, vi } from "vitest";
import type { FollowCheck, SceneShare } from "$lib/api";
import { LfsFollow, followStep, followedNotice } from "./follow.svelte";

const share = (bytes: number, files = 1) => ({ bytes, files });
const scene = (path: string, bytes = 10): SceneShare => ({ path, build: false, on: false, edited: false, open: true, alone: share(bytes) });
const ASK_ABOVE = 500 * 2 ** 20;
const check = (over: Partial<FollowCheck> = {}): FollowCheck => ({
  partial: true,
  toDownload: share(0, 0),
  offers: [],
  askAbove: ASK_ABOVE,
  ...over,
});

describe("following a partial repo's scenes (R17)", () => {
  it("downloads under the limit, asks above it, each amount once", () => {
    const told = new Set<string>();
    expect(followStep(check({ toDownload: share(100) }), told).download).toBe("auto");
    expect(followStep(check({ toDownload: share(100) }), told).download).toBe(null);
    expect(followStep(check({ toDownload: share(ASK_ABOVE + 1, 9) }), told).download).toBe("ask");
    expect(followStep(check({ toDownload: share(2000, 2), askAbove: 1000 }), told).download).toBe("ask");
    expect(followStep(check({ partial: false, toDownload: share(5) }), new Set()).download).toBe(null);
  });

  it("offers each scene open in Unity once, never one with nothing to get", () => {
    const told = new Set<string>();
    const offers = [scene("Sam.unity"), scene("Empty.unity", 0)];
    offers[1].alone = share(0, 0);
    expect(followStep(check({ offers }), told).offers.map((o) => o.path)).toEqual(["Sam.unity"]);
    expect(followStep(check({ offers }), told).offers).toEqual([]);
  });

  it("says what came down, what waits and which packs are new", () => {
    expect(followedNotice({ downloaded: share(0, 0), waiting: share(0, 0), newPacks: [], plan: null })).toBe(null);
    expect(
      followedNotice({ downloaded: share(2048, 3), waiting: share(0, 0), newPacks: ["Assets/EXTERNAL_PACKS/BitGem"], plan: null }),
    ).toBe("Downloaded 2.0 KB of LFS files for your scenes · new pack BitGem");
    expect(followedNotice({ downloaded: share(0, 0), waiting: share(1024, 2), newPacks: ["A", "B"], plan: null })).toMatch(
      / waits for your OK · 2 new packs$/,
    );
  });

  it("retries auto-download when the first attempt fails or is skipped", async () => {
    const follow = new LfsFollow();
    const download = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    follow.check(1, () => "C:/work/repo", download, async () => check({ toDownload: share(100) }));
    await vi.waitFor(() => expect(download).toHaveBeenCalledTimes(1));

    follow.check(1, () => "C:/work/repo", download, async () => check({ toDownload: share(100) }));
    await vi.waitFor(() => expect(download).toHaveBeenCalledTimes(2));
  });
});
