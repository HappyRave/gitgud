import { afterEach, describe, expect, it, vi } from "vitest";
import type { PackedModel } from "./packFbx";

/** A stand-in worker that keeps what it was sent until the test answers. */
class FakeWorker {
  static all: FakeWorker[] = [];
  sent: { id: number; url: string; kind: string }[] = [];
  onmessage: ((e: MessageEvent) => void) | null = null;
  onerror: ((e: ErrorEvent) => void) | null = null;
  onmessageerror: (() => void) | null = null;
  terminated = false;
  constructor() {
    FakeWorker.all.push(this);
  }
  terminate() {
    this.terminated = true;
  }
  postMessage(data: { id: number; url: string; kind: string } | { flush: true }) {
    this.sent.push(data as { id: number; url: string; kind: string });
  }
  answer(id: number, packed: Partial<PackedModel> | null) {
    this.onmessage?.({ data: packed ? { id, packed } : { id, error: { message: "gone", kind: "notDownloaded" } } } as MessageEvent);
  }
  ackFlush() {
    this.onmessage?.({ data: { flushed: true } } as MessageEvent);
  }
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetModules();
  FakeWorker.all = [];
});

describe("loadGeometry", () => {
  it("keeps a bounded number of jobs in the workers, handed out in the order asked", async () => {
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 4 });
    const { loadGeometry } = await import("./fbxPool");
    const jobs = Array.from({ length: 20 }, (_, i) => loadGeometry(`m://${i}`, i % 2 ? "fbx" : "glb"));

    const [a, b] = FakeWorker.all;
    expect(FakeWorker.all).toHaveLength(2);
    expect(a.sent.map((s) => s.url)).toEqual(Array.from({ length: 8 }, (_, i) => `m://${i * 2}`));
    expect(b.sent.map((s) => s.url)).toEqual(Array.from({ length: 8 }, (_, i) => `m://${i * 2 + 1}`));
    expect(b.sent[0].kind).toBe("fbx");

    a.answer(a.sent[0].id, { scale: 1, meshes: [], clips: [] });
    expect((await jobs[0]).scale).toBe(1);
    expect(a.sent.map((s) => s.url).at(-1)).toBe("m://16");

    b.answer(b.sent[0].id, null);
    await expect(jobs[1]).rejects.toMatchObject({ message: "gone", kind: "notDownloaded" });
    expect(b.sent.map((s) => s.url).at(-1)).toBe("m://17");
  });

  it("runs a newly opened model's jobs before those an earlier one left waiting", async () => {
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry, preferNewest } = await import("./fbxPool");
    for (let i = 0; i < 12; i++) {
      void loadGeometry(`old://${i}`, "fbx");
    }
    preferNewest();
    void loadGeometry("new://0", "fbx");
    void loadGeometry("new://1", "fbx");
    const [w] = FakeWorker.all;
    const answer = (n: number) => {
      for (const s of w.sent.slice(0, n)) {
        w.answer(s.id, { scale: 1, meshes: [], clips: [] });
      }
    };
    answer(3);
    expect(w.sent.slice(8).map((s) => s.url)).toEqual(["new://0", "new://1", "old://8"]);
  });

  it("fails a dead worker's jobs and gives the rest to its replacement", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry } = await import("./fbxPool");
    const jobs = Array.from({ length: 10 }, (_, i) => loadGeometry(`m://${i}`, "fbx"));
    for (const j of jobs) {
      j.catch(() => {});
    }
    const [dead] = FakeWorker.all;
    dead.onerror?.({ message: "out of memory" } as ErrorEvent);

    await expect(jobs[0]).rejects.toThrow("m://0: out of memory");
    await expect(jobs[7]).rejects.toThrow("out of memory");
    expect(dead.terminated).toBe(true);
    const [, fresh] = FakeWorker.all;
    expect(fresh.sent.map((s) => s.url)).toEqual(["m://8", "m://9"]);
    fresh.answer(fresh.sent[0].id, { scale: 2, meshes: [], clips: [] });
    expect((await jobs[8]).scale).toBe(2);
  });

  it("passes the cache URL on, and has workers keep their parses only once the pool has been idle", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry } = await import("./fbxPool");
    const flushes = () => FakeWorker.all[0].sent.filter((s) => "flush" in s).length;
    const one = loadGeometry("m://a", "fbx", "g://a");
    const two = loadGeometry("m://b", "fbx");
    const [w] = FakeWorker.all;
    expect(w.sent.map((s) => (s as { cache?: string }).cache)).toEqual(["g://a", undefined]);

    w.answer(w.sent[0].id, { scale: 1, meshes: [], clips: [] });
    await one;
    vi.advanceTimersByTime(5000);
    expect(flushes(), "a job still runs").toBe(0);

    w.answer(w.sent[1].id, { scale: 1, meshes: [], clips: [] });
    await two;
    vi.advanceTimersByTime(500);
    expect(flushes()).toBe(0);
    vi.advanceTimersByTime(600);
    expect(flushes()).toBe(1);
    vi.useRealTimers();
  });

  it("spreads small bursts across idle workers", async () => {
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 4 });
    const { loadGeometry } = await import("./fbxPool");
    const jobs = Array.from({ length: 4 }, (_, i) => loadGeometry(`m://${i}`, "fbx"));
    for (const j of jobs) {
      j.catch(() => {});
    }
    const [a, b] = FakeWorker.all;
    expect(a.sent.map((s) => s.url)).toEqual(["m://0", "m://2"]);
    expect(b.sent.map((s) => s.url)).toEqual(["m://1", "m://3"]);
  });

  it("rejects and frees slot when postMessage throws", async () => {
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry } = await import("./fbxPool");
    const origPost = FakeWorker.prototype.postMessage;
    let shouldThrow = true;
    FakeWorker.prototype.postMessage = function (this: FakeWorker, data: { id: number; url: string; kind: string }) {
      if (shouldThrow) {
        shouldThrow = false;
        throw new Error("clone failed");
      }
      return origPost.call(this, data);
    };
    try {
      await expect(loadGeometry("m://bad", "fbx")).rejects.toThrow("clone failed");
      const ok = loadGeometry("m://good", "fbx");
      const [w] = FakeWorker.all;
      expect(w.sent.map((s) => s.url)).toEqual(["m://good"]);
      w.answer(w.sent[0].id, { scale: 3, meshes: [], clips: [] });
      expect((await ok).scale).toBe(3);
    } finally {
      FakeWorker.prototype.postMessage = origPost;
    }
  });

  it("handles onerror followed by onmessageerror on the same dead worker", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry } = await import("./fbxPool");
    const job = loadGeometry("m://0", "fbx");
    job.catch(() => {});
    const [dead] = FakeWorker.all;
    dead.onerror?.({ message: "boom" } as ErrorEvent);
    dead.onmessageerror?.();
    await expect(job).rejects.toThrow("m://0: boom");
    expect(FakeWorker.all).toHaveLength(2);
    const next = loadGeometry("m://1", "fbx");
    FakeWorker.all[1].answer(FakeWorker.all[1].sent[0].id, { scale: 4, meshes: [], clips: [] });
    expect((await next).scale).toBe(4);
  });

  it("terminates idle workers after flushing and respawns them on demand", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 4 });
    const { loadGeometry, TERMINATE_IDLE_MS } = await import("./fbxPool");

    const first = loadGeometry("m://0", "fbx");
    const [w0, w1] = FakeWorker.all;
    expect(FakeWorker.all).toHaveLength(2);

    w0.answer(w0.sent[0].id, { scale: 1, meshes: [], clips: [] });
    await first;

    // Flushes at 1 s, stays alive until TERMINATE_IDLE_MS after flush.
    vi.advanceTimersByTime(1000);
    expect(w0.sent.some((s) => "flush" in s)).toBe(true);
    expect(w1.sent.some((s) => "flush" in s)).toBe(true);
    w0.ackFlush();
    w1.ackFlush();

    vi.advanceTimersByTime(TERMINATE_IDLE_MS - 1);
    expect(w0.terminated).toBe(false);
    expect(w1.terminated).toBe(false);

    vi.advanceTimersByTime(1);
    expect(w0.terminated).toBe(true);
    expect(w1.terminated).toBe(true);

    // Respawns fresh workers for the next job.
    const second = loadGeometry("m://1", "fbx");
    expect(FakeWorker.all).toHaveLength(4);
    const w2 = FakeWorker.all[2];
    w2.answer(w2.sent[0].id, { scale: 5, meshes: [], clips: [] });
    expect((await second).scale).toBe(5);
  });

  it("waits for an in-flight flush before terminating idle workers", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry, TERMINATE_IDLE_MS } = await import("./fbxPool");

    const p = loadGeometry("m://0", "fbx");
    const [w] = FakeWorker.all;
    w.answer(w.sent[0].id, { scale: 1, meshes: [], clips: [] });
    await p;

    vi.advanceTimersByTime(1000 + TERMINATE_IDLE_MS);
    expect(w.terminated).toBe(false);

    w.ackFlush();
    expect(w.terminated).toBe(true);
  });

  it("drops aborted waiting jobs before they ever reach a worker", async () => {
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("navigator", { hardwareConcurrency: 3 });
    const { loadGeometry } = await import("./fbxPool");
    const jobs = Array.from({ length: 8 }, (_, i) => loadGeometry(`m://${i}`, "fbx"));
    const ac = new AbortController();
    const aborted = loadGeometry("m://aborted", "fbx", undefined, ac.signal);
    const tail = loadGeometry("m://tail", "fbx");

    ac.abort(new Error("user closed preview"));
    await expect(aborted).rejects.toThrow("user closed preview");

    const [w] = FakeWorker.all;
    w.answer(w.sent[0].id, { scale: 1, meshes: [], clips: [] });
    await jobs[0];

    expect(w.sent.map((s) => s.url)).not.toContain("m://aborted");
    expect(w.sent.at(-1)?.url).toBe("m://tail");

    w.answer(w.sent.at(-1)!.id, { scale: 2, meshes: [], clips: [] });
    expect((await tail).scale).toBe(2);
  });
});
