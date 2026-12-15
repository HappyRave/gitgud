import { afterEach, expect, it } from "vitest";
import { prefs, storeTextSize } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { applyTextSize, stepTextSize } from "./textSize";

afterEach(() => storeTextSize(100));

it("steps through the sizes, stops at the ends, and remembers the pick", async () => {
  const calls = mockCommands({ set_text_size: () => null });
  const sent = () => calls.splice(0).map((c) => (c.args as { percent: number }).percent);

  await applyTextSize();
  await stepTextSize(1);
  expect(sent()).toEqual([100, 110]);
  expect(localStorage.getItem("gitgud.ui.textSize")).toBe("110");

  for (let i = 0; i < 6; i++) {
    await stepTextSize(1);
  }
  expect(prefs.textSize).toBe(150);
  expect(sent()).toEqual([120, 130, 140, 150]);

  await stepTextSize(0);
  await stepTextSize(-1);
  await stepTextSize(-1);
  expect(sent()).toEqual([100, 90]);
});
