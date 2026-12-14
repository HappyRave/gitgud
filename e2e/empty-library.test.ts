import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { launchApp } from "./app.ts";

const WAIT = { timeout: 10_000 };

test("an empty Library offers the repositories already on the PC", async (t) => {
  const home = mkdtempSync(join(tmpdir(), "gitgud-e2e-home-"));
  t.after(() => rmSync(home, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }));
  for (const name of ["boat", "old-jam"]) {
    const at = join(home, "Projects", name);
    mkdirSync(at, { recursive: true });
    execFileSync("git", ["init", "-q", at]);
  }

  const app = await launchApp({ GITGUD_LIBRARY: join(home, "library.json") });
  t.after(() => app.close());
  const { page } = app;

  await page.getByRole("heading", { name: "Found 2 repositories on this PC" }).waitFor(WAIT);
  await page.screenshot({ path: "e2e/out/empty-library.png" });
  await page.getByRole("checkbox", { name: /old-jam/ }).uncheck();
  await page.getByRole("button", { name: "Add 1 repository" }).click();

  const rows = page.locator(".lr");
  await rows.first().waitFor(WAIT);
  assert.equal(await rows.count(), 1);
  assert.match(await rows.first().innerText(), /boat/);
});
