import assert from "node:assert/strict";
import { test } from "node:test";
import type { Locator } from "playwright-core";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

/** R13: the inspector's sections stay put while you work. */
test("staging, selecting, outside edits, notices and the commit view move none of the inspector's landmarks", async (t) => {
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

  await page.getByText("first", { exact: true }).click();
  const detail = page.getByRole("region", { name: "Commit" });
  await detail.getByRole("heading", { name: "first" }).waitFor();
  const diffCol = detail.locator(".diff-col");
  assert.equal(await top(diffCol), base.diff, "the commit view's diff starts where the working copy's does");
});
