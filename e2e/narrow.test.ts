import assert from "node:assert/strict";
import { test } from "node:test";
import type { Locator } from "playwright-core";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";
import { still } from "./wait.ts";

/** R14 Reflow: every size down to the 340 × 240 minimum keeps its panes reachable and nothing scrolls sideways. */
test("the window reflows down to 340 × 240: drawer, stack, one pane at a time", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").commitAll("first commit");
  repo.write("a.txt", "a changed\n");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByRole("list", { name: "Changes" }).waitFor({ timeout: 30_000 });

  const at = async (width: number, height: number) => {
    await page.setViewportSize({ width, height });
    await page.waitForFunction(([w, h]) => innerWidth === w && innerHeight === h, [width, height]);
    await still(page);
    const { layout, scroll } = await page.evaluate(() => ({
      layout: document.querySelector<HTMLElement>(".body[data-layout]")?.dataset.layout,
      scroll: document.documentElement.scrollWidth,
    }));
    assert.ok(scroll <= width, `${width} × ${height} scrolls sideways (${scroll} px)`);
    return layout;
  };

  assert.equal(await at(1280, 800), "full");

  assert.equal(await at(700, 700), "drawer");
  await page.getByRole("button", { name: "Sidebar" }).click();
  await page.getByRole("navigation", { name: "Sidebar" }).getByText("Working copy").waitFor();
  await page.keyboard.press("Escape");

  assert.equal(await at(500, 760), "stack");
  await page.getByRole("list", { name: "Changes" }).getByRole("button", { name: "a.txt", exact: true }).click();
  await page.getByRole("region", { name: "Unstaged changes in a.txt" }).waitFor();
  await page.getByRole("button", { name: /^Files/ }).click();

  assert.equal(await at(340, 240), "switch");
  await page.getByRole("tab", { name: /Changes/ }).click();
  assert.ok(await page.getByRole("button", { name: /^Commit/ }).last().isVisible(), "Commit stays reachable");
  await page.getByRole("tab", { name: "History" }).click();
  await page.getByText("first commit").click();
  await page.getByRole("tab", { name: "Details" }).waitFor();
});

test("at 853 × 533, text at 150 % in the default window, the bars, the commit box, the jobs and Settings keep their places", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").commitAll("first commit");
  repo.write("a.txt", "a changed\n");
  repo.git("add", "a.txt");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.setViewportSize({ width: 853, height: 533 });
  await page.getByRole("list", { name: "Staged" }).waitFor({ timeout: 30_000 });
  await page.waitForFunction(() => innerWidth === 853 && innerHeight === 533);
  await still(page);

  const box = async (name: string, target: Locator) => {
    const at = await target.boundingBox();
    assert.ok(at, `${name} is drawn`);
    return { left: at.x, top: at.y, right: at.x + at.width, bottom: at.y + at.height };
  };
  const inside = async (name: string, target: Locator) => {
    const at = await box(name, target);
    assert.ok(at.left >= 0 && at.right <= 853 && at.top >= 0 && at.bottom <= 533, `${name} leaves the window: ${JSON.stringify(at)}`);
    return at;
  };
  const commit = page.getByRole("form", { name: "Commit" }).getByRole("button", { name: "Commit 1 file" });
  const before = await inside("Commit", commit);
  await inside("Redo", page.getByRole("button", { name: "Redo" }));

  await page.keyboard.press("Control+j");
  const drawer = await inside("the jobs", page.getByRole("region", { name: "Jobs" }));
  assert.deepEqual(await inside("Commit", commit), before, "Commit stays put when the jobs open");
  assert.ok(drawer.right <= before.left, "the jobs stop at the inspector");

  await page.keyboard.press("Control+,");
  const settings = page.getByRole("dialog", { name: "Settings" });
  const close = settings.getByRole("button", { name: "Close" });
  const top = await inside("Settings' Close", close);
  await settings.locator(".content").evaluate((el) => el.addEventListener("scrollend", () => (el.dataset.scrolled = ""), { once: true }));
  await settings.getByRole("navigation").getByRole("button", { name: "Coding Agents" }).click();
  await settings.locator(".content[data-scrolled]").waitFor({ timeout: 30_000 });
  assert.deepEqual(await inside("Settings' Close", close), top, "the title bar stays when a section is picked");
  const card = await box("Settings", settings);
  const content = await box("the sections", settings.locator(".content"));
  assert.ok(content.bottom <= card.bottom, `the sections end ${content.bottom - card.bottom} px below the window's edge`);
});
