import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

test("Ctrl + and Ctrl+0 scale the whole interface, and it holds across a reload", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "one\n").commitAll("first");
  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByText("first").first().waitFor({ timeout: 30_000 });

  const look = () => page.evaluate(() => ({ dpr: devicePixelRatio, width: innerWidth, dpx: document.documentElement.style.getPropertyValue("--dpx") }));
  const settle = async (times: number) => {
    // `--dpx` follows the ratio a frame later.
    const there = (want: number) =>
      Math.abs(devicePixelRatio - want) < 0.01 && Math.abs(parseFloat(document.documentElement.style.getPropertyValue("--dpx")) * want - 1) < 0.01;
    await page.waitForFunction(there, start.dpr * times, { timeout: 5000 });
    return look();
  };
  const start = await look();

  await page.keyboard.press("Control+=");
  await page.keyboard.press("Control+=");
  const large = await settle(1.2);
  assert.ok(Math.abs(large.width - start.width / 1.2) <= 2, `${start.width} px became ${large.width}`);
  await page.reload();
  await page.getByText("first").first().waitFor({ timeout: 30_000 });
  await settle(1.2);

  await page.keyboard.press("Control+0");
  assert.deepEqual(await settle(1), start);
});
