import assert from "node:assert/strict";
import type { Page } from "playwright-core";

export async function until(ok: () => boolean | Promise<boolean>, what: string, timeout = 30_000): Promise<void> {
  const end = Date.now() + timeout;
  while (!(await ok())) {
    assert.ok(Date.now() < end, `${what} within ${timeout} ms`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

/** Selector of what shows while something loads, for `still`. */
export const LOADING = '[role="progressbar"]';

/** Waits until the last change is laid out, nothing moves any more, and nothing matches `busy`. */
export async function still(page: Page, busy = ""): Promise<void> {
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await page.waitForFunction(
    (busy) =>
      (!busy || !document.querySelector(busy)) &&
      document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getComputedTiming().endTime === Infinity),
    busy,
    { timeout: 20_000 },
  );
}
