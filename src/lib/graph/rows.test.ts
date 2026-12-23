import { describe, expect, it, vi } from "vitest";
import type { Row } from "$lib/api";
import { RowStore } from "./rows.svelte";
import { CHUNK } from "./window";

const row = (i: number): Row => ({
  id: `id${i}`,
  shortId: `s${i}`,
  subject: `commit ${i}`,
  author: "a",
  time: 0,
  labels: [],
  wip: false,
  place: "straight",
  parentPlace: "straight",
  after: null,
  faded: false,
  layout: { node: 0, segments: [], overflow: false },
});

const fetcher = () => vi.fn(async (start: number, count: number) => Array.from({ length: count }, (_, i) => row(start + i)));

describe("RowStore", () => {
  it("fetches the chunks a range needs and serves rows from them", async () => {
    const fetch = fetcher();
    const store = new RowStore(fetch);

    await store.ensure({ start: CHUNK - 5, end: CHUNK + 5 });

    expect(fetch.mock.calls).toEqual([
      [0, CHUNK],
      [CHUNK, CHUNK],
    ]);
    expect(store.get(CHUNK + 3)?.subject).toBe(`commit ${CHUNK + 3}`);
    expect(store.get(5 * CHUNK)).toBeUndefined();
    expect(store.version).toBe(2);
  });

  it("never fetches a chunk twice, even while it is in flight", async () => {
    const fetch = fetcher();
    const store = new RowStore(fetch);

    await Promise.all([store.ensure({ start: 0, end: 10 }), store.ensure({ start: 5, end: 20 })]);
    await store.ensure({ start: 0, end: 30 });

    expect(fetch).toHaveBeenCalledTimes(1);
  });

  it("reset refetches and drops what was in flight before it", async () => {
    let release: (rows: Row[]) => void = () => {};
    const fetch = vi.fn((start: number) =>
      start === 0 && fetch.mock.calls.length === 1 ? new Promise<Row[]>((r) => (release = r)) : Promise.resolve([row(100)]),
    );
    const store = new RowStore(fetch);
    const stale = store.ensure({ start: 0, end: 10 });

    store.reset();
    await store.ensure({ start: 0, end: 10 });
    release([row(1)]);
    await stale;

    expect(fetch).toHaveBeenCalledTimes(2);
    expect(store.get(0)?.subject).toBe("commit 100");
  });

  it("keeps the error message when a fetch fails", async () => {
    const store = new RowStore(async () => {
      throw "repository 3 is not open";
    });

    await store.ensure({ start: 0, end: 10 });

    expect(store.error).toBe("repository 3 is not open");
    expect(store.get(0)).toBeUndefined();
  });

  it("clears the error once a fetch works again", async () => {
    const fetch = fetcher();
    fetch.mockRejectedValueOnce("busy");
    const store = new RowStore(fetch);
    await store.ensure({ start: 0, end: 10 });
    expect(store.error).toBe("busy");

    await store.ensure({ start: 0, end: 10 });
    expect(store.error).toBeNull();
  });

  it("a refresh shows each old chunk until its new rows land; a reset doesn't", async () => {
    const store = new RowStore(fetcher());
    await store.ensure({ start: 0, end: 10 });

    store.refresh();
    expect(store.get(3)).toBeUndefined();
    expect(store.shown(3)?.subject).toBe("commit 3");
    store.refresh();
    expect(store.shown(3)?.subject, "refreshed again before the rows came").toBe("commit 3");

    store.reset();
    expect(store.shown(3)).toBeUndefined();
  });
});
