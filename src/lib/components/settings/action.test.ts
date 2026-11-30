import { describe, expect, it } from "vitest";
import { Action } from "./action.svelte";

describe("Action", () => {
  it("clears the last error, runs once at a time, and reports a failure", async () => {
    const errors: (string | null)[] = [];
    const action = new Action((m) => errors.push(m));
    let release!: () => void;
    let runs = 0;

    const first = action.run(() => {
      runs++;
      return new Promise<void>((r) => (release = r));
    });
    expect(action.running).toBe(true);
    await action.run(async () => runs++);
    release();
    await first;
    expect(runs).toBe(1);
    expect(action.running).toBe(false);

    await action.run(async () => {
      throw new Error("disk full");
    });
    expect(errors).toEqual([null, null, "Error: disk full"]);
    expect(action.running).toBe(false);
  });
});
