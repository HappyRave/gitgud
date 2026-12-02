import assert from "node:assert/strict";
import { test } from "node:test";
import type { Locator } from "playwright-core";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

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
