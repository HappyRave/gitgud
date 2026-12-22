import { describe, expect, it } from "vitest";
import type { Choice } from "./property";
import { ResultDraft } from "./resultDraft.svelte";

/** A draft whose writes finish when the test says so. */
function held() {
  const writes: { done: () => void; fail: (reason: string) => void }[] = [];
  const draft = new ResultDraft(
    () => new Promise<void>((resolve, reject) => writes.push({ done: resolve, fail: reject })),
  );
  return { draft, writes };
}

const picks = (...ids: string[]) => new Map<string, Choice>(ids.map((id) => [id, "yours"]));

describe("ResultDraft", () => {
  it("keeps the picks it was built from, whatever is picked meanwhile", async () => {
    const { draft, writes } = held();
    const live = picks("a");
    const build = draft.build(live);
    expect(draft.building).toBe(true);
    live.set("b", "theirs");
    writes[0].done();
    await build;
    expect(draft.building).toBe(false);
    expect([...draft.built!.picks.keys()]).toEqual(["a"]);
  });

  it("drops an older build that ends after a newer one started", async () => {
    const { draft, writes } = held();
    const first = draft.build(picks("a"));
    const second = draft.build(picks("a", "b"));
    writes[0].fail("too late");
    await first;
    expect(draft.building).toBe(true);
    expect(draft.error).toBeNull();
    writes[1].done();
    await second;
    expect(draft.built?.picks.size).toBe(2);
  });

  it("shows nothing from a build the reset cut off", async () => {
    const { draft, writes } = held();
    const build = draft.build(picks("a"));
    draft.reset();
    writes[0].done();
    await build;
    expect(draft.built).toBeNull();
    expect(draft.building).toBe(false);
  });

  it("tells why a build failed and clears it on the next", async () => {
    const { draft, writes } = held();
    const build = draft.build(picks());
    writes[0].fail("disk full");
    await build;
    expect(draft.error).toBe("disk full");
    void draft.build(picks());
    expect(draft.error).toBeNull();
  });
});
