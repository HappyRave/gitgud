import { Failure, failure, refusal, type WireFailure } from "$lib/failure";
import { type BundledMesh, readMeshBundle } from "./meshBundle";
import { fetchGeometry } from "./geometryCache";
import type { PackedModel } from "./packFbx";
import type { PackedScene } from "./packScene";
import type { GeometryKind } from "./readGeometry";
import type { SceneFormat } from "./readScene";

type Kind = GeometryKind | "bundle" | "scene";
type Answer = { packed?: PackedModel; meshes?: BundledMesh[]; scene?: PackedScene };

/** A whole model file already downloaded, to parse: its bytes move to the worker. */
interface SceneJob {
  bytes: ArrayBuffer;
  format: SceneFormat;
  refs: string;
}

interface Job {
  id: number;
  /** The load it was asked for; see `preferNewest`. */
  epoch: number;
  url: string;
  kind: Kind;
  cache?: string;
  scene?: SceneJob;
  cleanup?: () => void;
  resolve: (a: Answer) => void;
  reject: (e: Error) => void;
}

export function abortError(signal: AbortSignal): Error {
  return signal.reason instanceof Error ? signal.reason : new Failure(String(signal.reason ?? "cancelled"), "cancelled");
}

/**
 * Jobs one worker holds at a time: enough that it stays busy while the main thread is
 * slow to hand out more, few enough that a scene's thousand files don't all hit the
 * backend at once and come back out of the order asked (nearest the camera first).
 */
const PER_WORKER = 8;

interface Slot {
  worker: Worker;
  busy: number;
  flushing: boolean;
}

let workers: Slot[] | null = null;
const waiting: Job[] = [];
/** Jobs handed out, with the worker holding each. */
const running = new Map<number, { job: Job; slot: Slot }>();
let next = 0;
let epoch = 0;

/**
 * A new model is being opened: its jobs go ahead of those still waiting for earlier
 * ones (a scene left half-loaded would otherwise hold the workers for seconds). The
 * earlier jobs still run after, filling the cache, since another view may share them.
 */
export function preferNewest() {
  epoch++;
}

function spawn(): Slot {
  const worker = new Worker(new URL("./fbx.worker.ts", import.meta.url), { type: "module" });
  const slot: Slot = { worker, busy: 0, flushing: false };
  worker.onmessage = (e: MessageEvent<{ id: number; error?: WireFailure; flushed?: boolean } & Answer>) => {
    if (e.data.flushed) {
      slot.flushing = false;
      maybeTerminate();
      return;
    }
    slot.busy--;
    const held = running.get(e.data.id);
    running.delete(e.data.id);
    if (e.data.error === undefined) {
      held?.job.resolve(e.data);
    } else {
      held?.job.reject(failure(e.data.error));
    }
    dispatch();
    idleSoon();
  };
  worker.onerror = (e) => fail(slot, e.message || "a model worker stopped");
  worker.onmessageerror = () => fail(slot, "a model worker sent what can't be read");
  return slot;
}

/** A worker died (out of memory on a huge file, a module that didn't load): its jobs fail, a new one takes its place. */
function fail(slot: Slot, why: string) {
  const all = pool();
  const idx = all.indexOf(slot);
  if (idx < 0) {
    return;
  }
  console.error(`Model worker failed: ${why}`);
  for (const [id, held] of running) {
    if (held.slot === slot) {
      running.delete(id);
      held.job.reject(new Failure(`${held.job.url}: ${why}`));
    }
  }
  slot.worker.terminate();
  all[idx] = spawn();
  dispatch();
  idleSoon();
}

function pool() {
  if (!workers) {
    const count = Math.max(1, Math.min(6, (navigator.hardwareConcurrency || 2) - 2));
    workers = Array.from({ length: count }, spawn);
  }
  return workers;
}

/**
 * How long the pool stays idle before workers send the meshes they parsed to be kept:
 * the protocol answers one request at a time, so keeping them mid-load would slow it.
 */
const IDLE_MS = 1000;
/** How long idle workers stay alive after flushing before being terminated to free V8 isolates. */
export const TERMINATE_IDLE_MS = 30_000;
const FLUSH_GRACE_MS = 10_000;
let idleTimer: ReturnType<typeof setTimeout> | undefined;
let terminateTimer: ReturnType<typeof setTimeout> | undefined;
let flushGraceTimer: ReturnType<typeof setTimeout> | undefined;
let terminateReady = false;

function cancelIdle() {
  clearTimeout(idleTimer);
  idleTimer = undefined;
  clearTimeout(terminateTimer);
  terminateTimer = undefined;
  clearTimeout(flushGraceTimer);
  flushGraceTimer = undefined;
  terminateReady = false;
}

function terminatePool() {
  cancelIdle();
  if (!workers || waiting.length > 0 || running.size > 0) {
    return;
  }
  for (const slot of workers) {
    slot.worker.terminate();
  }
  workers = null;
}

function maybeTerminate() {
  if (!terminateReady || !workers || waiting.length > 0 || running.size > 0) {
    return;
  }
  if (workers.every((slot) => !slot.flushing)) {
    terminatePool();
  }
}

function idleSoon() {
  cancelIdle();
  if (!workers || waiting.length > 0 || running.size > 0) {
    return;
  }
  idleTimer = setTimeout(() => {
    idleTimer = undefined;
    if (!workers || waiting.length > 0 || running.size > 0) {
      return;
    }
    for (const slot of workers) {
      slot.flushing = true;
      slot.worker.postMessage({ flush: true });
    }
    terminateTimer = setTimeout(() => {
      terminateTimer = undefined;
      terminateReady = true;
      maybeTerminate();
      if (workers && waiting.length === 0 && running.size === 0) {
        flushGraceTimer = setTimeout(terminatePool, FLUSH_GRACE_MS);
      }
    }, TERMINATE_IDLE_MS);
  }, IDLE_MS);
}

/** The next job to run: the newest load's, oldest first within it (jobs arrive in epoch order). */
function take(): Job {
  const newest = waiting[waiting.length - 1].epoch;
  let at = waiting.length - 1;
  while (at > 0 && waiting[at - 1].epoch === newest) {
    at--;
  }
  return waiting.splice(at, 1)[0];
}

/** Hands waiting jobs to the least-busy workers with room. */
function dispatch() {
  cancelIdle();
  const all = pool();
  while (waiting.length > 0) {
    let pick: Slot | null = null;
    for (const slot of all) {
      if (slot.busy < PER_WORKER && (!pick || slot.busy < pick.busy)) {
        pick = slot;
      }
    }
    if (!pick) {
      break;
    }
    const job = take();
    job.cleanup?.();
    job.cleanup = undefined;
    pick.busy++;
    running.set(job.id, { job, slot: pick });
    try {
      pick.worker.postMessage(
        { id: job.id, url: job.url, kind: job.kind, cache: job.cache, scene: job.scene },
        job.scene ? [job.scene.bytes] : [],
      );
    } catch (err) {
      pick.busy--;
      running.delete(job.id);
      job.reject(failure(err));
    }
  }
}

/** Runs a job in the workers, in the order asked; without workers (tests), in place. */
async function run(url: string, kind: Kind, cache?: string, scene?: SceneJob, signal?: AbortSignal): Promise<Answer> {
  if (signal?.aborted) {
    throw abortError(signal);
  }
  if (typeof Worker === "undefined") {
    if (scene) {
      const { readScene } = await import("./readScene");
      const out = { scene: (await readScene(scene.bytes, scene.format, scene.refs)).packed };
      if (signal?.aborted) {
        throw abortError(signal);
      }
      return out;
    }
    if (kind !== "bundle" && kind !== "scene") {
      try {
        return { packed: (await fetchGeometry(url, kind, cache)).packed };
      } catch (e) {
        throw failure(e);
      }
    }
    const res = await fetch(url, { signal });
    if (!res.ok) {
      throw await refusal(res);
    }
    return { meshes: (await readMeshBundle(await res.arrayBuffer())).meshes };
  }
  return new Promise((resolve, reject) => {
    const job: Job = { id: next++, epoch, url, kind, cache, scene, resolve, reject };
    if (signal) {
      const onAbort = () => {
        job.cleanup = undefined;
        const idx = waiting.indexOf(job);
        if (idx >= 0) {
          waiting.splice(idx, 1);
          reject(abortError(signal));
          if (waiting.length === 0 && running.size === 0) {
            idleSoon();
          }
        }
      };
      signal.addEventListener("abort", onAbort, { once: true });
      job.cleanup = () => signal.removeEventListener("abort", onAbort);
    }
    waiting.push(job);
    dispatch();
  });
}

/**
 * Parses a whole model file (materials, skinning, clips) off the main thread. `bytes` move
 * to the worker; `refs` is the model's `refUrl(REF_MARK)`.
 */
export async function parseScene(
  url: string,
  bytes: ArrayBuffer,
  format: SceneFormat,
  refs: string,
  signal?: AbortSignal,
): Promise<PackedScene> {
  const { scene } = await run(url, "scene", undefined, { bytes, format, refs }, signal);
  if (!scene) {
    throw new Failure(`nothing came back for ${url}`);
  }
  return scene;
}

/**
 * Fetches and parses a model file's geometry and clips off the main thread; with `cache`,
 * through the meshes gitgud keeps by content.
 */
export async function loadGeometry(url: string, kind: GeometryKind, cache?: string, signal?: AbortSignal): Promise<PackedModel> {
  const { packed } = await run(url, kind, cache, undefined, signal);
  if (!packed) {
    throw new Failure(`no geometry came back for ${url}`);
  }
  return packed;
}

/** Fetches and parses several of a scene's own meshes in one request, off the main thread. */
export async function loadMeshBundle(url: string, signal?: AbortSignal): Promise<BundledMesh[]> {
  const { meshes } = await run(url, "bundle", undefined, undefined, signal);
  if (!meshes) {
    throw new Failure(`no meshes came back for ${url}`);
  }
  return meshes;
}
