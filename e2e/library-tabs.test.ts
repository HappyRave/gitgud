import assert from "node:assert/strict";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";
import { cutLabels } from "./text.ts";

const WAIT = { timeout: 30_000 };

test("restored tabs open behind the shown one, ready before they are clicked", async (t) => {
  const repos = ["alpha", "beta"].map((name) => new TestRepo().write("a.txt", "a\n").commitAll(`${name} init`));
  t.after(() => repos.forEach((r) => r.remove()));
  repos[1].write("a.txt", "changed\n");

  const app = await launchApp();
  t.after(() => app.close());
  const { page } = app;
  await page.getByRole("region", { name: "Repositories" }).waitFor(WAIT);
  await page.evaluate(
    async (openPaths) => {
      const invoke = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } })
        .__TAURI_INTERNALS__.invoke;
      await invoke("library_save_tabs", { tabs: { openPaths, activePath: openPaths[0] } });
    },
    repos.map((r) => r.path),
  );
  await page.reload();
  await page.getByText("alpha init", { exact: true }).waitFor(WAIT);

  // The hidden tab's own pane lists its change, though nothing showed the tab yet.
  const hidden = page.locator(".view[hidden]").getByRole("group", { name: "Working copy pane", includeHidden: true });
  await hidden.getByText("a.txt").first().waitFor({ state: "attached", ...WAIT });

  await page.getByRole("tab").nth(2).click();
  await page.getByRole("listbox", { name: "Commits" }).getByText("beta init", { exact: true }).waitFor({ timeout: 1000 });
  await page.getByRole("group", { name: "Working copy pane" }).getByText("a.txt").first().waitFor({ timeout: 1000 });
});

test("library folder, repo add/filter/open tab, command palette, shortcut sheet, and settings", async (t) => {
  const alpha = new TestRepo();
  const beta = new TestRepo();
  t.after(() => alpha.remove());
  t.after(() => beta.remove());
  alpha.write("a.txt", "a\n").commitAll("alpha init");
  beta.write("b.txt", "b\n").commitAll("beta init");

  const app = await launchApp();
  t.after(() => app.close());
  const { page } = app;

  const main = page.getByRole("region", { name: "Repositories" });
  await main.waitFor(WAIT);

  // Create a nested Library folder via the sidebar UI.
  await page.getByRole("navigation", { name: "Library navigation" }).getByRole("button", { name: "+ new" }).click();
  const folderInput = page.getByLabel("New folder name");
  await folderInput.fill("Studio");
  await folderInput.press("Enter");
  await page.getByRole("navigation", { name: "Library navigation" }).getByText("Studio", { exact: true }).waitFor(WAIT);

  // Register both test repos without triggering the native OS folder picker.
  await page.evaluate(
    async ({ alphaPath, betaPath }) => {
      const invoke = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } })
        .__TAURI_INTERNALS__.invoke;
      await invoke("library_mutate", {
        op: {
          kind: "addRepos",
          entries: [
            { path: alphaPath, folderPath: "Studio", name: "alpha-game" },
            { path: betaPath, folderPath: "Studio", name: "beta-tools" },
          ],
        },
      });
    },
    { alphaPath: alpha.path, betaPath: beta.path },
  );

  // Reload so the Library store picks up the IPC-added repos without triggering OS dialogs.
  await page.reload();
  await main.waitFor(WAIT);
  await page.getByRole("button", { name: /All repositories/ }).click();
  await page.getByText("alpha-game", { exact: true }).waitFor(WAIT);
  await page.getByText("beta-tools", { exact: true }).waitFor(WAIT);

  const filter = page.getByLabel("Filter repositories");
  await filter.fill("alpha");
  assert.equal(await main.getByText("alpha-game", { exact: true }).count(), 1);
  assert.equal(await main.getByText("beta-tools", { exact: true }).count(), 0);
  await filter.press("Enter");

  // Repo opens in a workspace tab.
  await page.getByRole("listbox", { name: "Commits" }).waitFor(WAIT);

  // Command palette (Ctrl+K).
  await page.keyboard.press("Control+k");
  const pal = page.getByRole("dialog", { name: "Command palette" });
  await pal.waitFor(WAIT);
  assert.deepEqual(await cutLabels(page), []);
  await page.getByLabel("Filter commands").fill("settings");
  await page.keyboard.press("Escape");
  await pal.waitFor({ state: "detached", ...WAIT });

  // Shortcut sheet (?) with 2-step Escape: clear filter first, then close.
  await page.keyboard.press("?");
  const sheet = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await sheet.waitFor(WAIT);
  const sFilter = page.getByLabel("Filter shortcuts");
  await sFilter.fill("stage");
  assert.equal(await sFilter.inputValue(), "stage");
  await page.keyboard.press("Escape");
  await sheet.waitFor(WAIT);
  assert.equal(await sFilter.inputValue(), "");
  await page.keyboard.press("Escape");
  await sheet.waitFor({ state: "detached", ...WAIT });

  // Settings modal (Ctrl+,) with 2-column section rail and diagnostics.
  await page.keyboard.press("Control+,");
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.waitFor(WAIT);
  await settings.getByRole("navigation", { name: "Settings sections" }).waitFor(WAIT);
  await settings.locator(".path .dir").first().waitFor(WAIT);
  assert.deepEqual(await cutLabels(page), []);
  await settings.getByRole("button", { name: "Close" }).click();
  await settings.waitFor({ state: "detached", ...WAIT });
});
