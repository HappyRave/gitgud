import { describe, expect, it } from "vitest";
import { Activities } from "./activities.svelte";

describe("Activities", () => {
  it("tells the last one started, and goes back to the one before when it ends", async () => {
    const activities = new Activities();
    const [scan, read] = [Promise.withResolvers<number>(), Promise.withResolvers<void>()];
    const scanned = activities.run("Scanning…", () => scan.promise);
    const reading = activities.run("Reading…", () => read.promise);
    expect(activities.label).toBe("Reading…");
    read.resolve();
    await reading;
    expect(activities.label).toBe("Scanning…");
    scan.resolve(3);
    expect(await scanned).toBe(3);
    expect(activities.label).toBeNull();
  });

  it("forgets one that failed, and all of them when cleared", async () => {
    const activities = new Activities();
    await expect(activities.run("Reading…", () => Promise.reject(new Error("gone")))).rejects.toThrow("gone");
    expect(activities.label).toBeNull();

    const read = Promise.withResolvers<void>();
    const reading = activities.run("Reading…", () => read.promise);
    activities.clear();
    expect(activities.label).toBeNull();
    read.resolve();
    await reading;
    expect(activities.label).toBeNull();
  });
});
