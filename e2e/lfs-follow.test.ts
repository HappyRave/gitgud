import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

const guid = (n: number) => n.toString(16).padStart(32, "0");
const meta = (n: number) => `fileFormatVersion: 2\nguid: ${guid(n)}\n`;
const scene = (ids: number[]) =>
  "%YAML 1.1\n--- !u!1 &1\nGameObject:\n" + ids.map((n) => `  m_Ref: {fileID: 2800000, guid: ${guid(n)}, type: 3}\n`).join("");
/** Small enough to come down at once, under the test limit below. */
const ASK_ABOVE = 1000;

function isPointer(repo: TestRepo, path: string): boolean {
  return readFileSync(join(repo.path, path), "utf8").startsWith("version https://git-lfs.github.com/spec/v1");
}

test("a partial repo follows its scenes on pull, and asks before a download over the limit", async (t) => {
  const origin = new TestRepo();
  t.after(() => origin.remove());
  origin.git("lfs", "install", "--local");
  origin
    .write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n*.unity filter=lfs diff=lfs merge=lfs -text\n")
    .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.0f1\n")
    .write(
      "ProjectSettings/EditorBuildSettings.asset",
      `EditorBuildSettings:\n  m_Scenes:\n  - enabled: 1\n    path: Assets/Scenes/Main.unity\n    guid: ${guid(1)}\n`,
    )
    .write("Assets/Scenes/Main.unity", scene([3]))
    .write("Assets/Scenes/Main.unity.meta", meta(1))
    .write("Assets/Hull.png", "hull pixels")
    .write("Assets/Hull.png.meta", meta(3))
    .write("Assets/Unused.png", "unused pixels")
    .write("Assets/Unused.png.meta", meta(8))
    .commitAll("project");
  const remotes = mkdtempSync(join(tmpdir(), "gitgud-e2e-remote-"));
  t.after(() => rmSync(remotes, { recursive: true, force: true }));
  const bare = join(remotes, "origin.git");
  origin.git("init", "-q", "--bare", bare);
  origin.git("remote", "add", "origin", bare);
  origin.git("push", "-q", "-u", "origin", "main");

  // A clone with every LFS file left a pointer.
  const clone = new TestRepo();
  t.after(() => clone.remove());
  clone.git("lfs", "install", "--local");
  clone.git("remote", "add", "origin", bare);
  clone.git("fetch", "-q", "origin");
  clone.git(
    "-c",
    "filter.lfs.process=git-lfs filter-process --skip",
    "-c",
    "filter.lfs.smudge=git-lfs smudge --skip -- %f",
    "checkout",
    "-q",
    "-B",
    "main",
    "origin/main",
  );
  clone.git("branch", "-q", "--set-upstream-to", "origin/main");

  const app = await launchApp({ GITGUD_OPEN: clone.path, GITGUD_LFS_ASK_ABOVE: String(ASK_ABOVE) });
  t.after(() => app.close());
  const { page } = app;
  await page.getByText("project", { exact: true }).waitFor({ timeout: 10_000 });

  await page.keyboard.press("Control+K");
  const command = page.getByPlaceholder(/Type a command/);
  await command.fill("LFS downloads");
  await command.press("Enter");
  await page.getByRole("button", { name: /Keep only what I use/ }).click({ timeout: 15_000 });
  await page.getByRole("button", { name: /Keep only what I use/ }).waitFor({ state: "detached", timeout: 30_000 });
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "detached" });
  assert.equal(isPointer(clone, "Assets/Hull.png"), false, "the scene's texture came down");
  assert.equal(isPointer(clone, "Assets/Unused.png"), true, "an unused one stays in the cloud");

  // A small texture the scene now uses: the pull downloads it at once.
  origin
    .write("Assets/New.png", "new pixels")
    .write("Assets/New.png.meta", meta(20))
    .write("Assets/Scenes/Main.unity", scene([3, 20]))
    .commitAll("uses New.png");
  origin.git("push", "-q", "origin", "main");
  await page.keyboard.press("Control+Shift+L");
  await page.getByRole("status").filter({ hasText: "Downloaded" }).waitFor({ timeout: 30_000 });
  assert.equal(isPointer(clone, "Assets/New.png"), false);

  // One over the limit: the pull leaves it in the cloud and the heads-up asks.
  origin
    .write("Assets/Big.png", "x".repeat(ASK_ABOVE * 5))
    .write("Assets/Big.png.meta", meta(21))
    .write("Assets/Scenes/Main.unity", scene([3, 20, 21]))
    .commitAll("uses Big.png");
  origin.git("push", "-q", "origin", "main");
  await page.keyboard.press("Control+Shift+L");
  await page.getByRole("alert", { name: "LFS heads-up" }).waitFor({ timeout: 30_000 });
  assert.equal(isPointer(clone, "Assets/Big.png"), true, "nothing over the limit without an OK");
});
