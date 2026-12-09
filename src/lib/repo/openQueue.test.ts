import { describe, expect, it } from "vitest";
import { OpenQueue } from "$lib/repo/openQueue";

function opener(log: string[], name: string) {
  let finish!: () => void;
  const run = () => {
    log.push(`start ${name}`);
    return new Promise<void>((r) => (finish = r));
  };
  return { run, finish: () => finish() };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

describe("OpenQueue", () => {
  it("opens hidden tabs one at a time once the visible one is done", async () => {
    const queue = new OpenQueue();
    const log: string[] = [];
    const [a, b, c] = ["a", "b", "c"].map((n) => opener(log, n));

    queue.open(false, b.run);
    queue.open(true, a.run);
    queue.open(false, c.run);
    await settle();
    expect(log).toEqual(["start a"]);

    a.finish();
    await settle();
    expect(log).toEqual(["start a", "start b"]);

    b.finish();
    await settle();
    expect(log).toEqual(["start a", "start b", "start c"]);
  });

  it("opens hidden tabs right away when no tab is visible", async () => {
    const queue = new OpenQueue();
    const log: string[] = [];
    const b = opener(log, "b");

    queue.open(false, b.run);
    await settle();
    expect(log).toEqual(["start b"]);
  });

  it("holds hidden tabs back while a visible one opens", async () => {
    const queue = new OpenQueue();
    const log: string[] = [];
    const [a, b] = ["a", "b"].map((n) => opener(log, n));

    queue.open(true, a.run);
    queue.open(false, b.run);
    expect(log).toEqual(["start a"]);

    a.finish();
    await settle();
    expect(log).toEqual(["start a", "start b"]);
  });

  it("opens a waiting tab at once when it is shown, and only once", async () => {
    const queue = new OpenQueue();
    const log: string[] = [];
    const [a, b] = ["a", "b"].map((n) => opener(log, n));

    queue.open(true, a.run);
    const ticket = queue.open(false, b.run);
    ticket.promote();
    expect(log).toEqual(["start a", "start b"]);

    a.finish();
    b.finish();
    await settle();
    ticket.promote();
    expect(log).toEqual(["start a", "start b"]);
  });

  it("drops a tab closed before its turn", async () => {
    const queue = new OpenQueue();
    const log: string[] = [];
    const [a, b, c] = ["a", "b", "c"].map((n) => opener(log, n));

    queue.open(true, a.run);
    queue.open(false, b.run).cancel();
    queue.open(false, c.run);

    a.finish();
    await settle();
    expect(log).toEqual(["start a", "start c"]);
  });
});
