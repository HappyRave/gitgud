import { describe, expect, it } from "vitest";
import { SideFetches } from "./lfsFetch.svelte";

describe("SideFetches", () => {
  it("runs one fetch per side at a time and keeps each side's failure", async () => {
    const fetches = new SideFetches();
    let release!: () => void;
    let runs = 0;
    const first = fetches.run("before", () => {
      runs++;
      return new Promise<void>((r) => (release = r));
    });
    expect(fetches.running).toEqual({ before: true, after: false });
    await fetches.run("before", async () => void runs++);
    await fetches.run("after", async () => {
      throw "object not on the server";
    });
    release();
    await first;

    expect(runs).toBe(1);
    expect(fetches.running).toEqual({ before: false, after: false });
    expect(fetches.error).toEqual({ before: null, after: "object not on the server" });

    await fetches.run("after", async () => {
      throw new Error("offline");
    });
    expect(fetches.error.after).toBe("offline");
    fetches.reset();
    expect(fetches.error).toEqual({ before: null, after: null });
  });
});
