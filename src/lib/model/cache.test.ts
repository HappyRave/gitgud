import { BufferAttribute, BufferGeometry, Group, Line, LineBasicMaterial, Mesh, MeshStandardMaterial, Points, PointsMaterial, Texture } from "three";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelInfo } from "$lib/api";
import { modelMaterial } from "$lib/test/fixtures";
import { IDLE_CLEAR_DELAY, MODEL_CACHE_BUDGET, ModelCache, TRIM_DELAY } from "./cache";
import { loadShared, materialKey } from "./shared";
import type { LoadedModel } from "./load";

vi.mock("./load", async (orig) => ({
  ...(await orig<typeof import("./load")>()),
  loadModel: vi.fn(async () => model(12)),
}));

function image(width: number, height: number): Texture {
  const t = new Texture();
  t.image = { width, height };
  return t;
}

function model(vertices: number): LoadedModel {
  const geo = new BufferGeometry();
  geo.setAttribute("position", new BufferAttribute(new Float32Array(vertices * 3), 3));
  const map = image(4, 2);
  const root = new Group();
  root.add(new Mesh(geo, new MeshStandardMaterial({ map })));
  return { root, clips: [], approximated: [], missing: [] };
}

const meshOf = (m: LoadedModel) => m.root.children[0] as Mesh<BufferGeometry, MeshStandardMaterial>;

describe("ModelCache", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  });

  it("loads a key once, marks what it holds shared and counts its memory", async () => {
    const cache = new ModelCache();
    const load = vi.fn(async () => model(10));
    const a = await cache.model("k", load);
    const b = await cache.model("k", load);
    expect(load).toHaveBeenCalledTimes(1);
    expect(a).toBe(b);
    const mesh = meshOf(a);
    expect(mesh.geometry.userData.shared).toBe(true);
    expect(mesh.material.userData.shared).toBe(true);
    expect(mesh.material.map?.userData.shared).toBe(true);
    expect(cache.stats()).toEqual({ models: 1, materials: 0, bytes: 10 * 12 + 4 * 2 * 4 });
  });

  it("doesn't keep a failed load", async () => {
    const cache = new ModelCache();
    const load = vi.fn().mockRejectedValueOnce(new Error("not in that version")).mockResolvedValueOnce(model(1));
    await expect(cache.model("k", load)).rejects.toThrow("not in that version");
    await expect(cache.model("k", load)).resolves.toBeTruthy();
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("loads again what a texture failed to load for", async () => {
    const cache = new ModelCache();
    const load = vi.fn(async () => model(1));
    const first = await cache.model("k", load);
    meshOf(first).material.map!.userData.failed = true;
    const freed = [vi.spyOn(meshOf(first).geometry, "dispose"), vi.spyOn(meshOf(first).material, "dispose")];
    const again = await cache.model("k", load);
    expect(again).not.toBe(first);
    freed.forEach((dispose) => expect(dispose).toHaveBeenCalled());
    expect(await cache.model("k", load)).toBe(again);
    expect(load).toHaveBeenCalledTimes(2);

    const make = vi.fn(() => new MeshStandardMaterial({ map: image(1, 1) }));
    const blank = cache.material("m", make) as MeshStandardMaterial;
    expect(cache.material("m", make)).toBe(blank);
    blank.map!.userData.failed = true;
    expect(cache.material("m", make)).not.toBe(blank);
    expect(make).toHaveBeenCalledTimes(2);
  });

  it("drops the least recently used entry when over budget, and frees it", async () => {
    const cache = new ModelCache();
    cache.budget = 3 * 1200;
    const old = await cache.model("old", async () => model(100));
    const kept = await cache.model("kept", async () => model(100));
    await cache.model("old", async () => model(100));
    await cache.model("kept", async () => model(100));
    const dispose = vi.spyOn(meshOf(old).geometry, "dispose");
    await cache.model("new", async () => model(100));
    await vi.advanceTimersByTimeAsync(TRIM_DELAY);
    expect(dispose).toHaveBeenCalled();
    expect(cache.stats().models).toBe(2);
    expect(await cache.model("kept", async () => model(1))).toBe(kept);
  });

  it("counts its memory once for a burst of additions, not once per addition", async () => {
    const cache = new ModelCache();
    const stats = vi.spyOn(cache, "stats");
    await Promise.all(Array.from({ length: 50 }, (_, i) => cache.model(`k${i}`, async () => model(10))));
    for (let i = 0; i < 50; i++) {
      cache.material(`m${i}`, () => new MeshStandardMaterial());
    }
    expect(stats).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(TRIM_DELAY);
    expect(stats).toHaveBeenCalledTimes(1);
  });

  it("shares materials by key and frees everything on clear", async () => {
    const cache = new ModelCache();
    const make = vi.fn(() => new MeshStandardMaterial({ map: image(2, 2) }));
    const m = cache.material("mat", make);
    expect(cache.material("mat", make)).toBe(m);
    expect(make).toHaveBeenCalledTimes(1);
    const loaded = await cache.model("k", async () => model(5));
    const disposeMat = vi.spyOn(m, "dispose");
    const disposeGeo = vi.spyOn(meshOf(loaded).geometry, "dispose");
    expect(cache.stats()).toEqual({ models: 1, materials: 1, bytes: 5 * 12 + 32 + 16 });

    cache.clear();
    expect(disposeMat).toHaveBeenCalled();
    expect(disposeGeo).toHaveBeenCalled();
    expect(cache.stats()).toEqual({ models: 0, materials: 0, bytes: 0 });
  });

  it("tracks Line and Points geometries/materials, trims on async texture load, and disposes evicted in-flight models", async () => {
    const cache = new ModelCache();
    cache.budget = 100;

    const lineGeo = new BufferGeometry();
    lineGeo.setAttribute("position", new BufferAttribute(new Float32Array(12), 3));
    const lineMat = new LineBasicMaterial();
    const ptsGeo = new BufferGeometry();
    ptsGeo.setAttribute("position", new BufferAttribute(new Float32Array(6), 3));
    const ptsMat = new PointsMaterial();
    const root = new Group();
    root.add(new Line(lineGeo, lineMat), new Points(ptsGeo, ptsMat));

    await cache.model("lines", async () => ({ root, clips: [], approximated: [], missing: [] }));
    expect(lineGeo.userData.shared).toBe(true);
    expect(lineMat.userData.shared).toBe(true);
    expect(ptsGeo.userData.shared).toBe(true);
    expect(ptsMat.userData.shared).toBe(true);
    expect(cache.stats().bytes).toBe(72);

    const { textureEvents } = await import("./materials");
    const tex = new Texture();
    const asyncRoot = new Group();
    asyncRoot.add(new Mesh(new BufferGeometry(), new MeshStandardMaterial({ map: tex })));
    await cache.model("tex", async () => ({ root: asyncRoot, clips: [], approximated: [], missing: [] }));
    expect(cache.stats().models).toBe(2);
    tex.image = { width: 16, height: 16 };
    textureEvents.dispatchEvent(new Event("load"));
    await vi.advanceTimersByTimeAsync(TRIM_DELAY);
    expect(cache.stats().models).toBe(1);

    let resolveInFlight!: (m: LoadedModel) => void;
    const delayed = new Promise<LoadedModel>((r) => {
      resolveInFlight = r;
    });
    const delayedModel = model(4);
    const disposeDelayedGeo = vi.spyOn(meshOf(delayedModel).geometry, "dispose");
    const p = cache.model("inflight", () => delayed);
    cache.clear();
    resolveInFlight(delayedModel);
    await p;
    await vi.advanceTimersByTimeAsync(0);
    expect(disposeDelayedGeo).toHaveBeenCalled();
  });

  it("uses a 256 MiB default budget", () => {
    expect(MODEL_CACHE_BUDGET).toBe(256 * 1024 * 1024);
    expect(new ModelCache().budget).toBe(256 * 1024 * 1024);
    expect(IDLE_CLEAR_DELAY).toBe(60_000);
  });

  it("counts and disposes shared textures across entries only once the last holder is evicted", async () => {
    const cache = new ModelCache();
    const sharedTex = image(4, 4); // 64 bytes
    const mk = (verts: number) => {
      const geo = new BufferGeometry();
      geo.setAttribute("position", new BufferAttribute(new Float32Array(verts * 3), 3));
      const root = new Group();
      root.add(new Mesh(geo, new MeshStandardMaterial({ map: sharedTex })));
      return { root, clips: [], approximated: [], missing: [] } satisfies LoadedModel;
    };
    // Total shared texture = 64 B. Each model's geometry = 10 * 12 = 120 B.
    // Three models = 3 * 120 + 64 = 424 B. Budget = 200 B -> should evict 2 models (leaving 184 B),
    // and keep sharedTex alive until the last holder is evicted.
    cache.budget = 200;
    const disposeTex = vi.spyOn(sharedTex, "dispose");
    await cache.model("a", async () => mk(10));
    await cache.model("b", async () => mk(10));
    await cache.model("c", async () => mk(10));
    await vi.advanceTimersByTimeAsync(TRIM_DELAY);
    expect(cache.stats().models).toBe(1);
    expect(cache.stats().bytes).toBe(184);
    expect(disposeTex).not.toHaveBeenCalled();

    // Evicting the remaining holder by adding a larger unshared model disposes sharedTex.
    await cache.model("d", async () => model(20)); // 240 + 32 = 272 B > 200 B
    await vi.advanceTimersByTimeAsync(TRIM_DELAY);
    expect(cache.stats().models).toBe(1);
    expect(disposeTex).toHaveBeenCalledTimes(1);
  });

  it("clears after idleDelay when unretained, clears immediately when unretained and hidden, and stays warm while retained", async () => {
    vi.useFakeTimers();
    const origVis = Object.getOwnPropertyDescriptor(document, "visibilityState");
    let vis: DocumentVisibilityState = "visible";
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => vis });
    try {
      const cache = new ModelCache();
      cache.idleDelay = 1000;
      const release = cache.retain();
      await cache.model("k1", async () => model(4));

      await vi.advanceTimersByTimeAsync(5000);
      expect(cache.stats().models).toBe(1);

      release();
      await vi.advanceTimersByTimeAsync(999);
      expect(cache.stats().models).toBe(1);
      await vi.advanceTimersByTimeAsync(1);
      expect(cache.stats().models).toBe(0);

      // Re-populate while retained, then hide document: stays warm while a viewer holds it.
      const release2 = cache.retain();
      await cache.model("k2", async () => model(4));
      vis = "hidden";
      document.dispatchEvent(new Event("visibilitychange"));
      await vi.advanceTimersByTimeAsync(5000);
      expect(cache.stats().models).toBe(1);

      // Releasing while hidden clears immediately.
      release2();
      expect(cache.stats().models).toBe(0);

      // Unretained + hidden clears immediately on visibilitychange.
      vis = "visible";
      document.dispatchEvent(new Event("visibilitychange"));
      await cache.model("k3", async () => model(4));
      vis = "hidden";
      document.dispatchEvent(new Event("visibilitychange"));
      expect(cache.stats().models).toBe(0);
    } finally {
      if (origVis) {
        Object.defineProperty(document, "visibilityState", origVis);
      } else {
        delete (document as { visibilityState?: unknown }).visibilityState;
      }
      vi.useRealTimers();
    }
  });
});

describe("loadShared", () => {
  const info = (key: string | null): ModelInfo => ({ kind: "fbx", key, materials: [], remaps: {}, scale: 1, scene: null, fromDisk: 0 });
  const src = (key: string | null, onProgress = vi.fn()) => ({
    kind: "fbx" as const,
    url: "m://a.fbx",
    refUrl: (r: string) => r,
    imageUrl: (p: string) => p,
    info: info(key),
    onProgress,
  });

  it("loads a named file once and reports it done each time", async () => {
    const { loadModel } = await import("./load");
    vi.mocked(loadModel).mockClear();
    const cache = new ModelCache();
    const progress = vi.fn();
    const a = await loadShared(src("blob1"), cache);
    expect(await loadShared(src("blob1", progress), cache)).toBe(a);
    expect(progress).toHaveBeenCalledWith({ phase: "done" });
    await loadShared(src("blob2"), cache);
    await loadShared(src(null), cache);
    await loadShared(src(null), cache);
    expect(loadModel).toHaveBeenCalledTimes(4);
  });

  it("keeps a whole file per version, as the files it names can differ, but its meshes by content", async () => {
    const cache = new ModelCache();
    const head = { ...src("blob1"), url: "m://head/a.fbx" };
    const worktree = { ...src("blob1"), url: "m://worktree/a.fbx" };
    expect(await loadShared(worktree, cache)).not.toBe(await loadShared(head, cache));
    const meshes = (s: typeof head) => loadShared({ ...s, geometryOnly: true }, cache);
    expect(await meshes(worktree)).toBe(await meshes(head));
  });

  it("keeps a model apart when its materials are the caller's own, unless a worker strips them", async () => {
    const cache = new ModelCache();
    const geometry = (kind: "fbx" | "obj", shareMaterials?: false) =>
      loadShared({ ...src("blob1"), kind, geometryOnly: true, shareMaterials }, cache);
    expect(await geometry("obj", false)).not.toBe(await geometry("obj"));
    expect(await geometry("fbx", false)).toBe(await geometry("fbx"));
  });
});

describe("materialKey", () => {
  it("names a material only when its textures are named by content", () => {
    expect(materialKey(modelMaterial())).toMatch(/^mat\|/);
    expect(materialKey(modelMaterial({ baseMap: "a.png" }))).toBeNull();
    expect(materialKey(modelMaterial({ baseMap: "a.png", baseMapKey: "b1" }))).not.toBe(
      materialKey(modelMaterial({ baseMap: "a.png", baseMapKey: "b2" })),
    );
  });
});
