import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { launchApp, type App } from "./app.ts";

const SHOTS = join(import.meta.dirname, "out");

let app: App;

before(async () => {
  app = await launchApp();
});

after(async () => {
  await app?.close();
});

test("start page shows gitgud's own CPU, RAM and caches", async () => {
  const stats = app.page.getByTestId("app-stats");
  await stats.getByText(/^\d+%$/).waitFor({ timeout: 10_000 });
  const text = await stats.innerText();
  assert.match(text, /CPU\s*\d+%\s*RAM\s*\d+(\.\d)? (MB|GB)/);
  assert.equal(await app.page.getByRole("alert").count(), 0, "git was found");

  mkdirSync(SHOTS, { recursive: true });
  await app.page.screenshot({ path: join(SHOTS, "start.png") });
});

test("a stat opens the Vitals panel, and a right-click chooses what shows", async () => {
  const stats = app.page.getByTestId("app-stats");
  const ram = stats.getByRole("button", { name: /RAM/ });
  await stats.getByRole("button", { name: /CPU/ }).click();
  const panel = app.page.getByRole("dialog", { name: "Vitals" });
  await panel.getByText("Transferred today (all repositories)").waitFor();
  const box = await panel.boundingBox();
  const bar = await stats.boundingBox();
  assert.ok(box && bar && box.y > 0 && box.y + box.height <= bar.y, "the panel sits above the strip");
  await app.page.screenshot({ path: join(SHOTS, "vitals.png") });
  await app.page.keyboard.press("Escape");
  await panel.waitFor({ state: "detached" });

  await ram.click({ button: "right" });
  await app.page.getByRole("menuitemcheckbox", { name: "Memory" }).click();
  await ram.waitFor({ state: "detached" });
  await stats.getByRole("button", { name: /CPU/ }).click({ button: "right" });
  await app.page.getByRole("menuitemcheckbox", { name: "Memory" }).click();
  await ram.waitFor();
});
