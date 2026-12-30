import type { BufferGeometry, Line, Material, Mesh, Object3D, Points, Texture } from "three";
import type { LoadedModel } from "./load";
import { textureEvents } from "./runtime";

/** Roughly how much loaded model data the viewer keeps before dropping the least recently used. */
export const MODEL_CACHE_BUDGET = 256 * 1024 * 1024;
/** How long after the last addition the cache is trimmed to its budget, in ms. */
export const TRIM_DELAY = 250;
/** How long the cache stays warm when no viewer is visible or the window is hidden, in ms. */
export const IDLE_CLEAR_DELAY = 60_000;

interface Entry<T> {
  value: T;
  used: number;
}

export interface ModelCacheStats {
  models: number;
  materials: number;
  /** Estimated geometry and texture memory, in bytes. */
  bytes: number;
}

const isTexture = (v: unknown): v is Texture => !!v && typeof v === "object" && (v as Texture).isTexture === true;

const failedToLoad = (t: Texture) => t.userData.failed === true;

function texturesOf(m: Material): Texture[] {
  return Object.values(m).filter(isTexture);
}

function materialsOf(o: Object3D): Material[] {
  const renderable = o as Partial<Mesh & Line & Points>;
  if (!renderable.isMesh && !renderable.isLine && !renderable.isPoints) {
    return [];
  }
  return renderable.material ? [renderable.material].flat() : [];
}

/** Marks what a cached model or material holds, so a viewer releasing its scene leaves it alone. */
function markShared(geometries: BufferGeometry[], materials: Material[]) {
  for (const g of geometries) {
    g.userData.shared = true;
  }
  for (const m of materials) {
    m.userData.shared = true;
    for (const t of texturesOf(m)) {
      t.userData.shared = true;
    }
  }
}

function partsOf(root: Object3D) {
  const geometries = new Set<BufferGeometry>();
  const materials = new Set<Material>();
  root.traverse((o) => {
    const renderable = o as Partial<Mesh & Line & Points>;
    if (renderable.isMesh || renderable.isLine || renderable.isPoints) {
      if (renderable.geometry) {
        geometries.add(renderable.geometry);
      }
      for (const m of materialsOf(o)) {
        materials.add(m);
      }
    }
  });
  return { geometries: [...geometries], materials: [...materials] };
}

function geometryBytes(g: BufferGeometry): number {
  let n = g.index?.array.byteLength ?? 0;
  for (const a of Object.values(g.attributes)) {
    n += (a as { array?: ArrayLike<number> & { byteLength?: number } }).array?.byteLength ?? 0;
  }
  return n;
}

function textureBytes(t: Texture): number {
  const mipmaps = (t as Texture & { isCompressedTexture?: boolean }).isCompressedTexture
    ? (t.mipmaps as { data?: ArrayBufferView }[] | undefined)
    : undefined;
  if (mipmaps) {
    return mipmaps.reduce((n, m) => n + (m.data?.byteLength ?? 0), 0);
  }
  const img = t.image as { width?: number; height?: number } | null;
  return img?.width && img.height ? img.width * img.height * 4 : 0;
}

/** Bytes of `textures` that `seen` doesn't hold yet. */
function unseenBytes(textures: Texture[], seen: Set<object>): number {
  let n = 0;
  for (const t of textures) {
    if (!seen.has(t.source)) {
      seen.add(t.source);
      n += textureBytes(t);
    }
  }
  return n;
}

function disposeMaterialTextures(m: Material, textures: Set<Texture>, skipShared: boolean) {
  for (const t of texturesOf(m)) {
    if (!skipShared || !t.userData?.shared) {
      textures.add(t);
    }
  }
}

function disposeAll(geometries: BufferGeometry[], materials: Material[]) {
  const textures = new Set<Texture>();
  for (const g of geometries) {
    g.dispose();
  }
  for (const m of materials) {
    disposeMaterialTextures(m, textures, false);
    m.dispose();
  }
  for (const t of textures) {
    t.dispose();
  }
}

/** Releases GPU resources owned by a loaded model, skipping anything marked shared by the cache. */
export function disposeLoadedModel(m: LoadedModel | null | undefined) {
  if (!m) {
    return;
  }
  const textures = new Set<Texture>();
  m.root.traverse((o: Object3D) => {
    const renderable = o as { geometry?: { userData?: { shared?: boolean }; dispose(): void }; material?: Material | Material[]; userData?: { lit?: Material | Material[] } };
    if (renderable.geometry && !renderable.geometry.userData?.shared) {
      renderable.geometry.dispose();
    }
    const mats = [renderable.userData?.lit ?? renderable.material].flat().filter(Boolean) as Material[];
    for (const mat of mats) {
      if (mat.userData?.shared) {
        continue;
      }
      disposeMaterialTextures(mat, textures, true);
      mat.dispose();
    }
  });
  for (const t of textures) {
    t.dispose();
  }
}

/**
 * Loaded model files and Unity materials, by the backend's content key, shared by
 * every viewer: both sides of a compare and every reopening reuse them. Callers
 * clone what they put in a scene; the GPU data stays shared.
 */
export class ModelCache {
  budget = MODEL_CACHE_BUDGET;
  idleDelay = IDLE_CLEAR_DELAY;
  private models = new Map<string, Entry<Promise<LoadedModel>>>();
  /** Each loaded model's parts and geometry size, read once: a scene adds hundreds, each one trims. */
  private loaded = new Map<string, { geometries: BufferGeometry[]; materials: Material[]; textures: Texture[]; geometry: number }>();
  private materials = new Map<string, Entry<Material> & { textures: Texture[] }>();
  private clock = 0;
  private viewers = 0;
  private idleTimer: ReturnType<typeof setTimeout> | null = null;

  constructor() {
    textureEvents.addEventListener("load", () => this.scheduleTrim());
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", () => this.updateIdle());
    }
  }

  /** Marks that a viewer is actively displaying cached models; returns a function to release the hold. */
  retain(): () => void {
    this.viewers += 1;
    this.updateIdle();
    let released = false;
    return () => {
      if (released) {
        return;
      }
      released = true;
      this.viewers = Math.max(0, this.viewers - 1);
      this.updateIdle();
    };
  }

  private isDocumentHidden(): boolean {
    return typeof document !== "undefined" && document.visibilityState === "hidden";
  }

  private cancelIdle() {
    if (this.idleTimer !== null) {
      clearTimeout(this.idleTimer);
      this.idleTimer = null;
    }
  }

  private updateIdle() {
    if (this.models.size === 0 && this.materials.size === 0) {
      this.cancelIdle();
      return;
    }
    const hidden = this.isDocumentHidden();
    if (this.viewers === 0 && hidden) {
      this.cancelIdle();
      this.clear();
      return;
    }
    if (this.viewers === 0) {
      this.idleTimer ??= setTimeout(() => {
        this.idleTimer = null;
        if (this.viewers === 0) {
          this.clear();
        }
      }, this.idleDelay);
      return;
    }
    this.cancelIdle();
  }

  /** The model `key` names, loaded once with `load`. A failed load isn't kept, nor one a texture is missing from. */
  model(key: string, load: () => Promise<LoadedModel>): Promise<LoadedModel> {
    const hit = this.models.get(key);
    if (hit && !this.loaded.get(key)?.textures.some(failedToLoad)) {
      hit.used = ++this.clock;
      this.models.delete(key);
      this.models.set(key, hit);
      return hit.value;
    }
    const prev = this.loaded.get(key);
    if (prev) {
      disposeAll(prev.geometries, prev.materials);
    }
    const entry: Entry<Promise<LoadedModel>> = { value: load(), used: ++this.clock };
    this.models.delete(key);
    this.loaded.delete(key);
    this.models.set(key, entry);
    this.updateIdle();
    entry.value.then(
      (m) => {
        if (this.models.get(key) !== entry) {
          const { geometries, materials } = partsOf(m.root);
          disposeAll(geometries, materials);
          return;
        }
        const { geometries, materials } = partsOf(m.root);
        markShared(geometries, materials);
        const geometry = geometries.reduce((n, g) => n + geometryBytes(g), 0);
        this.loaded.set(key, { geometries, materials, textures: materials.flatMap(texturesOf), geometry });
        this.scheduleTrim();
        this.updateIdle();
      },
      () => {
        if (this.models.get(key) === entry) {
          this.models.delete(key);
          this.updateIdle();
        }
      },
    );
    return entry.value;
  }

  /** The material `key` names, made once with `make`, or again when one of its textures couldn't load. */
  material(key: string, make: () => Material): Material {
    const hit = this.materials.get(key);
    if (hit && !hit.textures.some(failedToLoad)) {
      hit.used = ++this.clock;
      this.materials.delete(key);
      this.materials.set(key, hit);
      return hit.value;
    }
    if (hit) {
      disposeAll([], [hit.value]);
    }
    const m = make();
    markShared([], [m]);
    this.materials.delete(key);
    this.materials.set(key, { value: m, used: ++this.clock, textures: texturesOf(m) });
    this.scheduleTrim();
    this.updateIdle();
    return m;
  }

  private trimTimer: ReturnType<typeof setTimeout> | null = null;

  /**
   * Trims once things settle: counting the memory walks every entry, and a scene adds
   * thousands of meshes and materials one by one.
   */
  private scheduleTrim() {
    this.trimTimer ??= setTimeout(() => {
      this.trimTimer = null;
      this.trim();
    }, TRIM_DELAY);
  }

  stats(): ModelCacheStats {
    const seen = new Set<object>();
    let bytes = 0;
    for (const m of this.loaded.values()) {
      bytes += m.geometry + unseenBytes(m.textures, seen);
    }
    for (const e of this.materials.values()) {
      bytes += unseenBytes(e.textures, seen);
    }
    return { models: this.models.size, materials: this.materials.size, bytes };
  }

  /** Frees everything; a viewer still showing a model re-uploads what it draws. */
  clear() {
    this.cancelIdle();
    if (this.trimTimer !== null) {
      clearTimeout(this.trimTimer);
      this.trimTimer = null;
    }
    const geometries = new Set<BufferGeometry>();
    const materials = new Set<Material>();
    for (const m of this.loaded.values()) {
      for (const g of m.geometries) {
        geometries.add(g);
      }
      for (const mat of m.materials) {
        materials.add(mat);
      }
    }
    for (const e of this.materials.values()) {
      materials.add(e.value);
    }
    const textures = new Set<Texture>();
    for (const mat of materials) {
      for (const t of texturesOf(mat)) {
        textures.add(t);
      }
    }
    for (const g of geometries) {
      g.dispose();
    }
    for (const t of textures) {
      t.dispose();
    }
    for (const mat of materials) {
      mat.dispose();
    }
    this.models.clear();
    this.loaded.clear();
    this.materials.clear();
  }

  /**
   * Drops the least recently used entries while over budget, keeping at least the newest.
   * Both maps are kept in order of use, so the oldest entry is the first.
   */
  private trim() {
    let bytes = this.stats().bytes;
    if (bytes <= this.budget || this.models.size + this.materials.size <= 1) {
      return;
    }
    const sourceRefs = new Map<object, number>();
    const materialRefs = new Map<Material, number>();
    const countEntry = (mats: Material[], textures: Texture[]) => {
      for (const m of new Set(mats)) {
        materialRefs.set(m, (materialRefs.get(m) ?? 0) + 1);
      }
      const seenSources = new Set<object>();
      for (const t of textures) {
        if (!seenSources.has(t.source)) {
          seenSources.add(t.source);
          sourceRefs.set(t.source, (sourceRefs.get(t.source) ?? 0) + 1);
        }
      }
    };
    for (const m of this.loaded.values()) {
      countEntry(m.materials, m.textures);
    }
    for (const e of this.materials.values()) {
      countEntry([e.value], e.textures);
    }

    const releaseEntry = (mats: Material[], textures: Texture[]) => {
      for (const m of new Set(mats)) {
        const left = (materialRefs.get(m) ?? 0) - 1;
        if (left <= 0) {
          materialRefs.delete(m);
          m.dispose();
        } else {
          materialRefs.set(m, left);
        }
      }
      const bySource = new Map<object, Texture[]>();
      for (const t of textures) {
        const list = bySource.get(t.source);
        if (list) {
          list.push(t);
        } else {
          bySource.set(t.source, [t]);
        }
      }
      for (const [source, list] of bySource) {
        const left = (sourceRefs.get(source) ?? 0) - 1;
        if (left <= 0) {
          sourceRefs.delete(source);
          bytes -= textureBytes(list[0]);
          for (const t of list) {
            t.dispose();
          }
        } else {
          sourceRefs.set(source, left);
        }
      }
    };

    const first = <T>(map: Map<string, T>) => map.entries().next().value;
    while (this.models.size + this.materials.size > 1 && bytes > this.budget) {
      const model = first(this.models);
      const material = first(this.materials);
      if (model && (!material || model[1].used < material[1].used)) {
        const loaded = this.loaded.get(model[0]);
        if (loaded) {
          bytes -= loaded.geometry;
          for (const g of loaded.geometries) {
            g.dispose();
          }
          releaseEntry(loaded.materials, loaded.textures);
        }
        this.loaded.delete(model[0]);
        this.models.delete(model[0]);
      } else if (material) {
        releaseEntry([material[1].value], material[1].textures);
        this.materials.delete(material[0]);
      }
    }
  }
}

/** The one cache every model viewer in the app shares. */
export const modelCache = new ModelCache();
