import assert from "node:assert/strict";
import { test } from "node:test";
import type { Locator } from "playwright-core";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";
import { STATES } from "./states.ts";

/** A cold open draws each toolbar button once, where it stays: counts arriving late moved them. */
test("a cold-opened tab's toolbar buttons never move", async (t) => {
  const diverged = STATES.find((s) => s.name === "diverged");
  assert.ok(diverged);
  const repo = diverged.make();
  t.after(() => repo.remove());
  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.locator("header.tb").waitFor({ timeout: 30_000 });

  // Every frame from the reload on, each button's left edge, by its name.
  await page.addInitScript(() => {
    const seen: Record<string, number[]> = ((window as unknown as { __lefts: typeof seen }).__lefts = {});
    const t0 = performance.now();
    const tick = () => {
      for (const b of document.querySelectorAll<HTMLElement>("header.tb > button, header.tb > span.pill")) {
        const name = (b.getAttribute("aria-label") ?? b.textContent ?? "").trim().split(/\s/)[0];
        const x = Math.round(b.getBoundingClientRect().left);
        const xs = (seen[name] ??= []);
        if (xs.at(-1) !== x) {
          xs.push(x);
        }
      }
      if (performance.now() - t0 < 3000) {
        requestAnimationFrame(tick);
      }
    };
    tick();
  });
  await page.reload();
  await page.getByRole("button", { name: /^Pull/ }).waitFor({ timeout: 10_000 });
  await page.waitForTimeout(3200);
  const lefts = await page.evaluate(() => (window as unknown as { __lefts: Record<string, number[]> }).__lefts);

  assert.ok(["Fetch", "Pull2", "Push1", "Stash…"].every((n) => n in lefts), `buttons seen: ${Object.keys(lefts).join(", ")}`);
  const moved = Object.entries(lefts).filter(([, xs]) => xs.length > 1);
  assert.deepEqual(moved, [], "a toolbar button moved after it first showed");
});

/** R13: the inspector's sections stay put while you work. */
test("staging, selecting, outside edits and notices move none of the inspector's landmarks; only the splitters do", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").write("b.txt", "b\n").commitAll("first");
  repo.write("a.txt", "a changed\n").write("b.txt", "b changed\n").write("c.txt", "new\n");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;

  const changes = page.getByRole("list", { name: "Changes" });
  await changes.waitFor({ timeout: 10_000 });
  const top = async (l: Locator) => {
    const box = await l.boundingBox();
    assert.ok(box, "landmark on screen");
    return Math.round(box.y);
  };
  const landmarks = {
    changes: page.getByRole("heading", { name: /^Changes \d/ }),
    staged: page.getByRole("heading", { name: /^Staged \d/ }),
    diff: page.locator(".diffbox"),
    commit: page.getByRole("button", { name: /^Commit/ }).last(),
  };
  const measure = async () =>
    Object.fromEntries(await Promise.all(Object.entries(landmarks).map(async ([k, l]) => [k, await top(l)] as const)));
  const base = await measure();
  const same = async (step: string) => assert.deepEqual(await measure(), base, `${step} moved something`);

  await changes.getByRole("button", { name: "a.txt", exact: true }).click();
  await page.getByRole("region", { name: "Unstaged changes in a.txt" }).waitFor();
  await same("selecting a file");

  await page.keyboard.press("Space");
  await page.getByRole("list", { name: "Staged" }).getByRole("button", { name: "a.txt", exact: true }).waitFor({ timeout: 10_000 });
  await same("staging it");

  repo.write("d.txt", "from outside\n");
  await page.getByRole("list", { name: "Untracked" }).getByRole("button", { name: "d.txt", exact: true }).waitFor({ timeout: 10_000 });
  await same("a new file from outside");

  await page.getByRole("button", { name: "Commit options" }).click();
  await page.getByRole("group", { name: "Commit options" }).waitFor();
  await same("opening the commit options");
  await page.getByRole("button", { name: "Commit options" }).click();

  // The line between Staged and Changes trades height with Changes: the diff stays put.
  const stagedLine = page.getByRole("separator", { name: "Resize staged list" });
  await stagedLine.focus();
  for (let i = 0; i < 5; i++) {
    await page.keyboard.press("ArrowDown");
  }
  const resized = await measure();
  assert.equal(resized.staged, base.staged, "Staged's header stays");
  assert.equal(resized.changes, base.changes + 80, "Changes starts lower");
  assert.equal(resized.diff, base.diff, "the diff stays");

  // The commit view sizes its file list on its own, and leaves the working copy's panes alone.
  await page.getByText("first", { exact: true }).click();
  const detail = page.getByRole("region", { name: "Commit" });
  await detail.getByRole("heading", { name: "first" }).waitFor();
  const diffCol = detail.locator(".diff-col");
  const commitDiff = await top(diffCol);
  await detail.getByRole("separator", { name: "Resize changed files list" }).focus();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  assert.equal(await top(diffCol), commitDiff - 32, "the commit view's diff moved up");
  await detail.getByRole("button", { name: "Back to working copy" }).click();
  await changes.waitFor();
  assert.deepEqual(await measure(), resized, "the commit view's drag moved the working copy");
});
