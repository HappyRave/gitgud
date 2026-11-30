import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

test("selected text gets a Copy menu, and Settings › Remotes switches a remote to HTTPS", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "hello\n").commitAll("first commit message");
  repo.git("remote", "add", "origin", "git@ssh.bitbucket.org:studio/boat.git");
  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;

  await page.getByText("first commit message", { exact: true }).click({ timeout: 10_000 });
  const heading = page.getByRole("region", { name: "Commit" }).getByRole("heading", { name: "first commit message" });
  await heading.waitFor();
  await heading.evaluate((el) => getSelection()!.selectAllChildren(el));
  await heading.click({ button: "right" });
  await page.getByRole("menuitem", { name: /Copy/ }).waitFor();
  await page.keyboard.press("Escape");

  await page.getByRole("menu").waitFor({ state: "detached" });
  await page.getByRole("option").first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /^Copy hash/ }).waitFor();
  assert.equal(await page.getByRole("menuitem", { name: /^Copy Ctrl/ }).count(), 0, "the row's own menu, not the text one");
  await page.keyboard.press("Escape");

  await page.keyboard.press("Control+,");
  const remotes = page.locator("#sec-remotes");
  await remotes.getByRole("button", { name: "Switch to HTTPS" }).click({ timeout: 10_000 });
  await remotes.getByRole("button", { name: "Switch to SSH" }).waitFor();
  assert.equal(repo.git("remote", "get-url", "origin").trim(), "https://bitbucket.org/studio/boat.git");
});
