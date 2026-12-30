import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { launchApp, webviewPid } from "./app.ts";
import { TestRepo } from "./repo.ts";

/** Commits in a repo whose hook takes `seconds`, and clicks Close `times` once it runs. */
async function closeWhileCommitting(repo: TestRepo, seconds: number, times: number) {
  repo.write("a.txt", "a\n").commitAll("first");
  repo.write("a.txt", "changed\n").git("add", "a.txt");
  repo.write(".git/hooks/pre-commit", `#!/bin/sh\ntouch .git/hook-runs\nsleep ${seconds}\n`);
  const app = await launchApp({ GITGUD_OPEN: repo.path });
  const { page } = app;
  await page.getByRole("textbox", { name: "Commit message" }).fill("slow one", { timeout: 10_000 });
  await page.getByRole("button", { name: "Commit 1 file" }).click();
  const deadline = Date.now() + 20_000;
  while (!existsSync(join(repo.path, ".git/hook-runs"))) {
    if (Date.now() > deadline) {
      await app.close();
      throw new Error("the pre-commit hook never started");
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  const clicked = Date.now();
  for (let i = 0; i < times; i++) {
    await page.getByRole("button", { name: "Close", exact: true }).click();
  }
  return { app, ended: app.exited.then(() => Date.now() - clicked) };
}

test("closing during a commit waits for it", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  const { app, ended } = await closeWhileCommitting(repo, 3, 1);
  t.after(() => app.close());
  await ended;
  assert.equal(repo.git("log", "-1", "--format=%s").trim(), "slow one");
  assert.equal(existsSync(join(repo.path, ".git/gitgud/oplog/pending.json")), false);
});

test("the window's WebView2 is found by its folder, and gone once the app is closed", async (t) => {
  const app = await launchApp();
  t.after(() => app.close());
  assert.ok(webviewPid(app.profile), "running");
  await app.close();
  assert.equal(webviewPid(app.profile), undefined);
});

test("closing a second time leaves at once", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  const { app, ended } = await closeWhileCommitting(repo, 8, 2);
  t.after(() => app.close());
  assert.ok((await ended) < 5000);
});
