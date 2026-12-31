import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

/** Spec §6: a change outside gitgud is visible within 300 ms on small repos. */
const TARGET_MS = 300;

test("files changed outside gitgud show up without a refresh button", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write(".gitignore", "Library/\n").write("Assets/a.txt", "a\n").commitAll("first");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByText("All committed").waitFor({ timeout: 30_000 });

  const t0 = performance.now();
  repo.write("Assets/new.txt", "outside\n");
  await page.getByRole("list", { name: "Untracked" }).getByTitle("Assets/new.txt", { exact: true }).waitFor({ timeout: 5_000 });
  const ms = performance.now() - t0;
  console.log(`outside edit visible after ${ms.toFixed(0)} ms`);
  assert.ok(ms <= TARGET_MS, `took ${ms.toFixed(0)} ms`);

  // The WIP row appears on top of the graph as the tree turned dirty.
  await page.locator(".subject .text").first().filter({ hasText: "Uncommitted changes" }).waitFor({ timeout: 5_000 });

  // Ignored folders churn without effect: a later change shows, this one doesn't.
  repo.write("Library/cache.bin", "noise").write("Assets/later.txt", "outside\n");
  await page.getByRole("list", { name: "Untracked" }).getByTitle("Assets/later.txt", { exact: true }).waitFor({ timeout: 5_000 });
  assert.equal(await page.getByText("Library/cache.bin").count(), 0);
});

test("a commit made in a terminal appears in the graph", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").commitAll("first");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByText("first", { exact: true }).waitFor({ timeout: 30_000 });

  repo.write("a.txt", "b\n").commitAll("from the terminal");
  repo.git("tag", "v1");

  await page.getByText("from the terminal", { exact: true }).waitFor({ timeout: 5_000 });
  const first = page.getByRole("listbox", { name: "Commits" }).getByRole("option").first();
  await first.getByText("v1", { exact: true }).waitFor({ timeout: 5_000 });
  assert.deepEqual(await first.locator(".label").allInnerTexts(), ["main", "v1"]);
});

test("a commit its hook refuses still shows the files the hook changed", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").write("b.txt", "b\n").commitAll("first");
  repo.write(".git/hooks/pre-commit", "#!/bin/sh\necho formatted > b.txt\necho not formatted >&2\nexit 1\n");
  repo.write("a.txt", "changed\n");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;

  await page.getByRole("button", { name: "Stage all (Changes)" }).click({ timeout: 30_000 });
  await page.getByRole("textbox", { name: "Commit message" }).fill("refused");
  await page.getByRole("button", { name: "Commit 1 file" }).click();

  await page.getByRole("list", { name: "Changes" }).getByTitle("b.txt", { exact: true }).waitFor({ timeout: 5_000 });
  await page.getByText("not formatted").first().waitFor({ timeout: 5_000 });
});
