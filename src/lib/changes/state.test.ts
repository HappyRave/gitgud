import { describe, expect, it } from "vitest";
import { ChangesFilter, changesFilterFor, forgetRevisionFilter, revisionFilterFor } from "./state.svelte";

describe("ChangesFilter state", () => {
  it("tracks text, extensions, folds, and clears text/exts", () => {
    const filter = new ChangesFilter();
    expect(filter.active).toBe(false);

    filter.text = "ext:cs boat";
    filter.toggleExt("png");
    filter.openFolds(["Assets/Art", "Assets/Code"]);
    filter.setFold("Assets/Code", false);

    expect(filter.active).toBe(true);
    expect(filter.exts.has("png")).toBe(true);
    expect(filter.folds.get("Assets/Art")).toBe(true);
    expect(filter.folds.get("Assets/Code")).toBe(false);

    filter.clear();
    expect(filter.text).toBe("");
    expect(filter.exts.size).toBe(0);
    expect(filter.active).toBe(false);
  });

  it("forgets revision filters per repo id without disturbing working-copy filters", () => {
    const rev = revisionFilterFor(901);
    const wc = changesFilterFor("C:/work/state-test");
    rev.text = "scene";
    wc.text = "prefab";

    forgetRevisionFilter(901);

    const fresh = revisionFilterFor(901);
    expect(fresh).not.toBe(rev);
    expect(fresh.text).toBe("");
    expect(changesFilterFor("C:/work/state-test").text).toBe("prefab");

    forgetRevisionFilter(901);
    wc.clear();
  });
});
