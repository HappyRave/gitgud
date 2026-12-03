import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

/** R14 Reflow: every size down to the 340 × 240 minimum keeps its panes reachable and nothing scrolls sideways. */
test("the window reflows down to 340 × 240: drawer, stack, one pane at a time", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").commitAll("first commit");
  repo.write("a.txt", "a changed\n");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByRole("list", { name: "Changes" }).waitFor({ timeout: 10_000 });

  const at = async (width: number, height: number) => {
    await page.setViewportSize({ width, height });
    await page.waitForFunction(([w, h]) => innerWidth === w && innerHeight === h, [width, height]);
    await page.waitForTimeout(200);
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
  await page.getByRole("button", { name: "Changes", exact: true }).click();

  assert.equal(await at(340, 240), "switch");
  await page.getByRole("tab", { name: /Changes/ }).click();
  assert.ok(await page.getByRole("button", { name: /^Commit/ }).last().isVisible(), "Commit stays reachable");
  await page.getByRole("tab", { name: "History" }).click();
  await page.getByText("first commit").click();
  await page.getByRole("tab", { name: "Details" }).waitFor();
});
