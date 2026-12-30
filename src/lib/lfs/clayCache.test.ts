import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelInfo, ModelScene } from "$lib/api";
import { CLAY_VERSION, clayKey, forgetPictures, keepPicture, keptPicture, picturesOf } from "./clayCache";

const SCENE = { nodes: [], missing: [], clips: [] } as unknown as ModelScene;

function info(over: Partial<ModelInfo> = {}): ModelInfo {
  return { kind: "prefab", key: "abc", materials: [], remaps: {}, scale: 1, scene: SCENE, fromDisk: 0, ...over } as ModelInfo;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("clayKey", () => {
  it("is the same for the same prefab, versioned, and changes with its scene or its model files", async () => {
    const key = await clayKey(info({ models: { "A.fbx": info({ key: "1" }), "B.fbx": info({ key: "2" }) } }));

    expect(key).toMatch(new RegExp(`^clay\\|[0-9a-f]{64}\\|${CLAY_VERSION}$`));
    expect(await clayKey(info({ models: { "B.fbx": info({ key: "2" }), "A.fbx": info({ key: "1" }) } }))).toBe(key);
    expect(await clayKey(info({ models: { "A.fbx": info({ key: "1" }), "B.fbx": info({ key: "3" }) } }))).not.toBe(key);
    expect(await clayKey(info({ scene: { ...SCENE, missing: ["gone"] } }))).not.toBe(await clayKey(info()));
    expect(await clayKey(info({ key: "def" }))).not.toBe(await clayKey(info()));
  });
});

describe("a repo's pictures", () => {
  const png = () => new Blob(["png"]);
  let live: Set<string>;

  beforeEach(() => {
    live = new Set();
    let made = 0;
    URL.createObjectURL = vi.fn(() => {
      const url = `blob:${++made}`;
      live.add(url);
      return url;
    });
    URL.revokeObjectURL = vi.fn((url: string) => void live.delete(url));
    forgetPictures(7);
  });

  it("are asked for once, and again when a mesh was missing or the drawing failed", async () => {
    const pictures = picturesOf(7);
    const make = vi.fn(async () => ({ url: "blob:x", whole: true }));
    expect(await Promise.all([pictures.get("A.prefab", make), pictures.get("A.prefab", make)])).toEqual(Array(2).fill({ url: "blob:x", whole: true }));
    expect(make).toHaveBeenCalledTimes(1);

    const partial = vi.fn(async () => ({ url: "blob:y", whole: false }));
    await pictures.get("B.prefab", partial);
    await pictures.get("B.prefab", partial);
    expect(partial).toHaveBeenCalledTimes(2);

    const failing = vi.fn(async () => Promise.reject(new Error("no WebGL")));
    await expect(pictures.get("C.prefab", failing)).rejects.toThrow("no WebGL");
    await expect(pictures.get("C.prefab", failing)).rejects.toThrow("no WebGL");
    expect(failing).toHaveBeenCalledTimes(2);
  });

  it("are freed once no prefab has their content", () => {
    const pictures = picturesOf(7);
    pictures.known("A.prefab", "one");
    const url = pictures.add("A.prefab", "one", png());
    expect(pictures.known("Copy.prefab", "one")).toBe(url);
    pictures.known("A.prefab", "two");
    expect(live).toEqual(new Set([url]));
    pictures.known("Copy.prefab", "two");
    expect(live.size).toBe(0);
  });

  it("drawn with meshes missing give way to the whole one", () => {
    const pictures = picturesOf(7);
    pictures.add("A.prefab", null, png());
    const better = pictures.add("A.prefab", null, png());
    expect(live).toEqual(new Set([better]));
    const whole = pictures.add("A.prefab", "one", png());
    expect(live).toEqual(new Set([whole]));
  });

  it("are all freed when the repo closes, one still being drawn included", () => {
    const pictures = picturesOf(7);
    pictures.add("A.prefab", "one", png());
    pictures.add("B.prefab", null, png());
    const other = picturesOf(8).add("A.prefab", "one", png());
    forgetPictures(7);
    expect(live).toEqual(new Set([other]));
    expect(pictures.add("C.prefab", "three", png())).toBeNull();
    expect(live).toEqual(new Set([other]));
    expect(picturesOf(7)).not.toBe(pictures);
    forgetPictures(8);
  });
});

describe("kept pictures", () => {
  it("reads a kept picture as a PNG, and none on 404", async () => {
    const fetch = vi.fn(async (url: string) =>
      url.includes("hit") ? new Response(new Uint8Array([1, 2, 3])) : new Response("no", { status: 404 }),
    );
    vi.stubGlobal("fetch", fetch);

    const png = await keptPicture(7, "clay|hit|1");
    expect(png?.type).toBe("image/png");
    expect(png?.size).toBe(3);
    expect(String(fetch.mock.calls[0][0])).toContain("geometry");
    expect(String(fetch.mock.calls[0][0])).toContain("repo=7");
    expect(await keptPicture(7, "clay|miss|1")).toBeNull();
  });

  it("keeps and reads back an empty picture: a prefab with no mesh to draw", async () => {
    const fetch = vi.fn(async (_url: string, init?: RequestInit) =>
      init?.method === "POST" ? new Response("") : new Response(new Uint8Array()),
    );
    vi.stubGlobal("fetch", fetch);

    await keepPicture(7, "clay|empty|1", new Blob());
    expect((fetch.mock.calls[0][1]?.body as ArrayBuffer).byteLength).toBe(0);
    expect((await keptPicture(7, "clay|empty|1"))?.size).toBe(0);
  });

  it("posts a picture to keep, and only logs a failure", async () => {
    const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response("full", { status: 500 }));
    vi.stubGlobal("fetch", fetch);
    const error = vi.spyOn(console, "error").mockImplementation(() => {});

    await keepPicture(7, "clay|x|1", new Blob(["png"], { type: "image/png" }));

    expect(fetch.mock.calls[0][1]?.method).toBe("POST");
    // No content type, so no CORS preflight.
    expect(fetch.mock.calls[0][1]?.body).toBeInstanceOf(ArrayBuffer);
    expect(error).toHaveBeenCalledWith(expect.stringContaining("can't keep clay picture"));
  });
});
