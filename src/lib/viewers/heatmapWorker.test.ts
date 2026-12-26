import { beforeEach, describe, expect, it, vi } from "vitest";
import { HeatmapWorker } from "./heatmapWorker";

/** Stands in for the browser's Worker: the test reads what it was sent, and answers for it. */
class FakeWorker {
  static last: FakeWorker;
  onmessage: (e: { data: unknown }) => void = () => {};
  onerror: (e: { message: string }) => void = () => {};
  sent: Record<string, unknown>[] = [];
  terminate = vi.fn();
  constructor() {
    FakeWorker.last = this;
  }
  postMessage(message: Record<string, unknown>) {
    this.sent.push(message);
  }
  /** The ids of the paints asked for. */
  get paints() {
    return this.sent.filter((m) => "id" in m).map((m) => m.id as number);
  }
}

const picture = (name: string) => ({ name }) as unknown as HTMLImageElement;
const bitmap = () => ({ close: vi.fn() });

describe("HeatmapWorker", () => {
  let decode: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    decode = vi.fn(() => Promise.resolve(bitmap()));
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("createImageBitmap", decode);
  });

  it("sends the pair before the paint of it, and answers with the heatmap", async () => {
    const heat = new HeatmapWorker();
    heat.setPair(picture("a"), picture("b"), 4, 2);
    const paint = heat.paint("rgb", 2);
    const worker = FakeWorker.last;
    await vi.waitFor(() => expect(worker.sent).toHaveLength(2));
    expect(worker.sent[0]).toMatchObject({ pair: 1, w: 4, h: 2 });
    expect(worker.sent[1]).toEqual({ id: 1, pair: 1, channel: "rgb", gain: 2 });

    const drawn = bitmap();
    worker.onmessage({ data: { id: 1, bitmap: drawn, changed: 3, maxDelta: 9 } });
    expect(await paint).toEqual({ bitmap: drawn, changed: 3, maxDelta: 9 });
  });

  it("answers only the newest paint, and frees a picture that comes too late", async () => {
    const heat = new HeatmapWorker();
    heat.setPair(picture("a"), picture("b"), 1, 1);
    const first = heat.paint("rgb", 1);
    const worker = FakeWorker.last;
    await vi.waitFor(() => expect(worker.paints).toEqual([1]));
    const second = heat.paint("rgb", 4);
    expect(await first).toBeNull();

    const late = bitmap();
    worker.onmessage({ data: { id: 1, bitmap: late, changed: 0, maxDelta: 0 } });
    expect(late.close).toHaveBeenCalled();
    await vi.waitFor(() => expect(worker.paints).toEqual([1, 2]));
    worker.onmessage({ data: { id: 2, error: "out of memory" } });
    await expect(second).rejects.toThrow("out of memory");
  });

  it("skips a pair that was replaced while it was read", async () => {
    const heat = new HeatmapWorker();
    const skipped = [bitmap(), bitmap()];
    decode.mockResolvedValueOnce(skipped[0]).mockResolvedValueOnce(skipped[1]);
    heat.setPair(picture("a"), picture("b"), 1, 1);
    heat.setPair(picture("c"), picture("d"), 2, 2);
    void heat.paint("rgb", 1);
    const worker = FakeWorker.last;
    await vi.waitFor(() => expect(worker.sent).toHaveLength(2));
    expect(worker.sent[0]).toMatchObject({ pair: 2 });
    expect(skipped.every((b) => b.close.mock.calls.length === 1)).toBe(true);
  });

  it("fails the paint of a picture that can't be read, and still paints the next pair", async () => {
    const heat = new HeatmapWorker();
    decode.mockRejectedValueOnce(new Error("bad image"));
    heat.setPair(picture("a"), picture("b"), 1, 1);
    await expect(heat.paint("rgb", 1)).rejects.toThrow("bad image");
    heat.setPair(picture("c"), picture("d"), 1, 1);
    void heat.paint("rgb", 1);
    await vi.waitFor(() => expect(FakeWorker.last.paints).toEqual([2]));
  });

  it("a worker that dies fails what waits on it; a stopped one just ends it", async () => {
    const dying = new HeatmapWorker();
    const lost = dying.paint("rgb", 1);
    await vi.waitFor(() => expect(FakeWorker.last.paints).toEqual([1]));
    FakeWorker.last.onerror({ message: "crashed" });
    await expect(lost).rejects.toThrow("crashed");
    expect(dying.dead).toBe(true);
    expect(await dying.paint("rgb", 1)).toBeNull();

    const stopped = new HeatmapWorker();
    const ended = stopped.paint("rgb", 1);
    await vi.waitFor(() => expect(FakeWorker.last.paints).toEqual([1]));
    stopped.stop();
    expect(await ended).toBeNull();
    expect(FakeWorker.last.terminate).toHaveBeenCalled();
  });
});
