import { describe, expect, it, vi } from "vitest";
import type { NewsOf, SceneShare } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { LfsFollow, followedNotice } from "./follow.svelte";

const share = (bytes: number, files = 1) => ({ bytes, files });
const scene = (path: string, bytes = 10): SceneShare => ({ path, build: false, on: false, edited: false, open: true, alone: share(bytes) });
const news = (over: Partial<NewsOf<"follow">> = {}): NewsOf<"follow"> => ({
  id: 1,
  kind: "follow",
  toDownload: share(0, 0),
  ask: false,
  offers: [],
  fresh: [],
  ...over,
});

describe("following a partial repo's scenes (R17)", () => {
  it("asks about a download above the limit until it's dismissed or came down", () => {
    mockCommands({ notify: () => null });
    const follow = new LfsFollow();
    follow.take(news({ toDownload: share(900, 3), ask: true }), "C:/work/repo");
    expect(follow.waiting).toEqual(share(900, 3));
    follow.take(news({ toDownload: share(900, 3) }), "C:/work/repo");
    expect(follow.waiting).toEqual(share(900, 3));
    follow.take(news(), "C:/work/repo");
    expect(follow.waiting).toBeNull();
  });

  it("offers a fresh scene while Unity has it open", () => {
    mockCommands({ notify: () => null });
    const follow = new LfsFollow();
    const [sam, ada] = [scene("Sam.unity"), scene("Ada.unity")];
    follow.take(news({ offers: [sam, ada], fresh: [sam, ada] }), "C:/work/repo");
    follow.dismissOffer();
    expect(follow.offers).toEqual([ada]);
    follow.take(news({ offers: [sam, ada] }), "C:/work/repo");
    expect(follow.offers).toEqual([ada]);
    follow.take(news({ offers: [sam] }), "C:/work/repo");
    expect(follow.offers).toEqual([]);
  });

  it("sends a notification only while gitgud isn't focused", () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    try {
      const calls = mockCommands({ notify: () => null });
      const sam = scene("Assets/Sam.unity", 2048);
      new LfsFollow().take(news({ offers: [sam], fresh: [sam] }), "C:/work/repo");
      expect(calls.map((c) => c.args)).toEqual([{ title: "gitgud · repo", body: "Sam is open in Unity: 2.0 KB not downloaded" }]);
      focus.mockReturnValue(true);
      new LfsFollow().take(news({ offers: [sam], fresh: [sam] }), "C:/work/repo");
      expect(calls).toHaveLength(1);
    } finally {
      focus.mockRestore();
    }
  });

  it("says what came down, what waits and which packs are new", () => {
    expect(followedNotice({ downloaded: share(0, 0), waiting: share(0, 0), newPacks: [], plan: null })).toBe(null);
    expect(
      followedNotice({ downloaded: share(2048, 3), waiting: share(0, 0), newPacks: ["Assets/EXTERNAL_PACKS/BitGem"], plan: null }),
    ).toBe("Downloaded 2.0 KB of LFS files for followed scenes · new pack BitGem");
    expect(followedNotice({ downloaded: share(0, 0), waiting: share(1024, 2), newPacks: ["A", "B"], plan: null })).toMatch(
      / awaiting confirmation · 2 new packs$/,
    );
  });
});
