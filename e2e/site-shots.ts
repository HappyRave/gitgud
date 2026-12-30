import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "playwright-core";
import { launchApp } from "./app.ts";
import { bigRepo, skyhop, skyhopPrefabs } from "./demo.ts";
import { LOADING, still } from "./wait.ts";

// Screenshots for the website (site/static/shots/<name>-<dark|light>.png), taken from the debug build
// on the demo repos. Run: pnpm tauri build --debug --no-bundle, then node e2e/site-shots.ts [name...]

const OUT = join(import.meta.dirname, "..", "site", "static", "shots");
const WAIT = { timeout: 20_000 };
const only = process.argv.slice(2);
const posix = (p: string) => p.replaceAll("\\", "/");

// An ext:: transport that runs the real upload-pack and sends its output at 3 MiB/s.
const THROTTLE = `import { spawn } from "node:child_process";
const [service, repo] = process.argv.slice(2);
const git = spawn("git", [service, repo], { stdio: ["pipe", "pipe", "inherit"] });
process.stdin.pipe(git.stdin);
git.stdout.on("data", (chunk) => {
  git.stdout.pause();
  process.stdout.write(chunk, () => setTimeout(() => git.stdout.resume(), (chunk.length * 1000) / (3 << 20)));
});
git.on("exit", (code) => { process.exitCode = code ?? 1; });
`;

type Clip = { x: number; y: number; width: number; height: number };

// The site's small cards show a 4:3 crop of the 1440 × 900 window.
const CARD = { width: 800, height: 600 };

async function shoot(page: Page, name: string, clip?: Clip) {
  if (only.length && !only.includes(name)) {
    return;
  }

  for (const theme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme: theme });
    await page.waitForFunction((t) => document.documentElement.dataset.theme === t, theme);
    await still(page, ".ripple");
    await page.screenshot({ path: join(OUT, `${name}-${theme}.png`), clip });
  }
  console.log("shot", name);
}

async function open(repo: string, ready: string) {
  const app = await launchApp({ GITGUD_OPEN: repo });
  await app.page.setViewportSize({ width: 1440, height: 900 });
  await app.page.getByText(ready, { exact: true }).first().waitFor(WAIT);
  await still(app.page, LOADING);
  return app;
}

let app: Awaited<ReturnType<typeof open>> | undefined;
const root = mkdtempSync(join(tmpdir(), "gitgud-shots-"));
mkdirSync(OUT, { recursive: true });
try {
  const sky = skyhop(join(root, "skyhop"));
  app = await open(sky, "Higher jump to reach the far islands");
  let page = app.page;

  await page.getByRole("list", { name: "Changes" }).getByRole("button", { name: "Assets/Scripts/PlayerController.cs", exact: true }).click();
  await page.getByRole("region", { name: "Unstaged changes in Assets/Scripts/PlayerController.cs" }).waitFor(WAIT);
  await shoot(page, "overview");

  await page.getByRole("button", { name: "Assets/Scripts/ScoreBoard.cs", exact: true }).click();
  await page.getByRole("textbox", { name: "Commit message" }).fill("Score board shows three digits");
  // This height puts the whole hunk and the commit box in one 4:3 crop.
  await page.setViewportSize({ width: 1440, height: 870 });
  await shoot(page, "commit", { x: 920, y: 456, width: 520, height: 390 });
  await page.setViewportSize({ width: 1440, height: 900 });

  await page.getByText("Wind zones push the player sideways", { exact: true }).click();
  await page.keyboard.press("Control+F");
  await page.keyboard.type("jump");
  await page.getByRole("search").getByText(/ of \d/).waitFor(WAIT);
  await page.getByRole("search").locator(".scan").waitFor({ state: "detached", ...WAIT });
  await shoot(page, "history", { x: 214, y: 72, width: 704, height: 528 });

  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+K");
  await page.getByPlaceholder(/Type a command/).waitFor(WAIT);
  await shoot(page, "palette");
  await page.keyboard.press("Escape");

  if (!only.length || only.includes("sync")) {
    const bare = `${sky}-origin.git`;
    const other = join(root, "other");
    execFileSync("git", ["clone", "-q", bare, other]);
    mkdirSync(join(other, "Assets", "Textures"));
    // Over 100 objects, so git indexes the pack and shows "Receiving objects" with a speed.
    for (let i = 0; i < 150; i++) {
      writeFileSync(join(other, "Assets", "Textures", `cliff_${i}.bytes`), randomBytes(200 << 10));
    }
    const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=Grace Hopper", "-c", "user.email=grace@skyhop.invalid", ...args], { cwd: other });
    git("add", "-A");
    git("commit", "-q", "-m", "Cliff textures for the far islands");
    git("push", "-q", "origin", "main");

    const script = join(root, "throttle.mjs");
    writeFileSync(script, THROTTLE);
    const local = (...args: string[]) => execFileSync("git", args, { cwd: sky });
    local("config", "protocol.ext.allow", "always");
    local("remote", "set-url", "origin", `ext::node ${posix(script)} %s ${posix(bare)}`);

    // The progress sits in the strip; a small window keeps it readable on a card.
    await page.setViewportSize(CARD);
    await page.getByRole("button", { name: "Fetch" }).click();
    const fetching = page.getByRole("button", { name: /^Jobs: Fetch.*Receiving/ });
    await fetching.getByText(/^[2-9]\d%$/).waitFor(WAIT);
    await shoot(page, "sync");
    await page.keyboard.press("Control+J");
    await page.getByRole("region", { name: "Jobs" }).getByRole("button", { name: "Cancel" }).click();
  }
  await app.close();
  app = undefined;

  if (!only.length || only.includes("big-repo")) {
    app = await open(bigRepo(join(root, "starport"), 50_000), "Fix input rebinding in the editor");
    await shoot(app.page, "big-repo");
    await app.close();
    app = undefined;
  }

  if (!only.length || only.includes("unity")) {
    app = await open(skyhopPrefabs(join(root, "prefabs", "skyhop")), "Faster, higher player after playtest");
    page = app.page;
    await page.getByRole("region", { name: "Branches" }).getByRole("button", { name: /floaty-jump/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Merge into main…" }).click();
    await page.getByRole("dialog").getByRole("button", { name: /Merge/ }).click();
    await page.getByLabel("Merge by property for Assets/Prefabs/Player.prefab").getByRole("table", { name: "Changes" }).waitFor(WAIT);
    await page.getByRole("button", { name: /^Jobs: / }).waitFor({ state: "detached", ...WAIT });
    await shoot(page, "unity");
  }
} finally {
  await app?.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
