import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { afterEach, type TestContext } from "node:test";
import { chromium, type Browser, type Page } from "playwright-core";
import { GITCONFIG } from "./isolate.ts";

const EXE = join(import.meta.dirname, "..", "target", "debug", process.platform === "win32" ? "gitgud.exe" : "gitgud");
const CONNECT_TIMEOUT_MS = 30_000;
const DRAWN_TIMEOUT_MS = 60_000;
const CLOSE_TIMEOUT_MS = 60_000;

export interface App {
  page: Page;
  /** Its throwaway folder, deleted by `close`. */
  profile: string;
  /** Its exit code, once it has ended by itself. */
  exited: Promise<number | null>;
  close(): Promise<void>;
}

const open = new Set<Page>();

// Under `node --test` only: the screenshot scripts start the app too. Runs before a test's own
// `t.after`, so the window is still there to photograph.
if (process.env.NODE_TEST_CONTEXT) {
  afterEach(async (ctx) => {
    const t = ctx as TestContext;
    if (t.passed) {
      return;
    }
    const name = t.name.replace(/[^\w-]+/g, "-").slice(0, 80);
    for (const [i, page] of [...open].entries()) {
      const path = join(import.meta.dirname, "out", "failed", `${name}-${i + 1}.png`);
      await page.screenshot({ path, timeout: 5000 }).then(
        () => console.error(`failed: see ${path}`),
        (err) => console.error(`no screenshot of the failure: ${err}`),
      );
    }
  });
}

/**
 * Starts the debug build (`pnpm tauri build --debug --no-bundle`) with WebView2's
 * DevTools port open and a throwaway profile, and attaches Playwright to its window.
 */
export async function launchApp(env: Record<string, string> = {}, exe = EXE): Promise<App> {
  if (process.platform !== "win32") {
    throw new Error("e2e attaches over WebView2 CDP, which only exists on Windows");
  }
  const profile = mkdtempSync(join(tmpdir(), "gitgud-e2e-"));
  // gitgud can write to the global git config: a copy, never the tracked file.
  const gitconfig = join(profile, "gitconfig");
  copyFileSync(GITCONFIG, gitconfig);
  const child = spawn(exe, [], {
    env: {
      ...process.env,
      GIT_CONFIG_GLOBAL: gitconfig,
      GITGUD_GIT_SETTINGS: join(profile, "git.json"),
      GITGUD_LIBRARY: join(profile, "library.json"),
      // Port 0: each window gets a free one, so test files can run side by side.
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=0",
      WEBVIEW2_USER_DATA_FOLDER: profile,
      ...env,
    },
    stdio: "inherit",
  });
  const exited = new Promise<number | null>((done) => child.once("exit", done));
  let browser: Browser | undefined;
  let page: Page | undefined;
  let webview: number | undefined;
  const close = async () => {
    if (page) {
      open.delete(page);
    }
    await browser?.close();
    // On a busy machine taskkill misses processes, and those it ends keep the profile open for
    // seconds. WebView2 also outlives a gitgud that quit by itself.
    const deadline = Date.now() + CLOSE_TIMEOUT_MS;
    const retryable = new Set(["EBUSY", "EPERM", "ENOTEMPTY", "EACCES"]);
    for (;;) {
      if (child.exitCode === null && child.pid) {
        killTree(child.pid, basename(exe));
      }
      try {
        rmSync(profile, { recursive: true, force: true });
        return;
      } catch (err) {
        const code = (err as NodeJS.ErrnoException | null)?.code;
        if (Date.now() > deadline || (code !== undefined && !retryable.has(code))) {
          throw err;
        }
      }
      await new Promise((r) => setTimeout(r, 200));
      webview ??= webviewPid(profile);
      if (webview) {
        killTree(webview, "msedgewebview2.exe");
      }
    }
  };
  try {
    browser = await connect(child, profile);
    webview = await browserPid(browser).catch(() => undefined);
    page = await firstPage(browser);
    open.add(page);
    await drawn(page, !!env.GITGUD_OPEN);
    return { page, profile, exited, close };
  } catch (err) {
    await close();
    throw err;
  }
}

async function connect(child: ChildProcess, profile: string): Promise<Browser> {
  const deadline = Date.now() + CONNECT_TIMEOUT_MS;
  let lastErr: unknown;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(`gitgud exited with code ${child.exitCode} before the window opened`);
    }
    try {
      // WebView2 writes the port it took there, on the first line.
      const port = readFileSync(join(profile, "EBWebView", "DevToolsActivePort"), "utf8").split("\n")[0];
      return await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    } catch (err) {
      lastErr = err;
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  throw new Error(`no WebView2 DevTools after ${CONNECT_TIMEOUT_MS} ms`, { cause: lastErr });
}

async function firstPage(browser: Browser): Promise<Page> {
  const context = browser.contexts()[0];
  if (!context) {
    throw new Error("WebView2 exposed no browser context");
  }
  const page = context.pages()[0] ?? (await context.waitForEvent("page"));
  await page.waitForLoadState("domcontentloaded");
  return page;
}

/** Waits for the tabs, and for the repo `GITGUD_OPEN` names: its refs and files, or why it can't open. */
async function drawn(page: Page, opensRepo: boolean) {
  await page.waitForFunction(
    (opensRepo) => {
      const has = (selector: string) => document.querySelector(selector) !== null;
      if (!opensRepo) {
        return has('[role="tablist"][aria-label="Repositories"]');
      }
      return has(".errbar") || (has("header.tb button.act") && !has(".wc > .unread"));
    },
    opensRepo,
    { timeout: DRAWN_TIMEOUT_MS },
  );
}

async function browserPid(browser: Browser): Promise<number | undefined> {
  const session = await browser.newBrowserCDPSession();
  const { processInfo } = await session.send("SystemInfo.getProcessInfo");
  await session.detach();
  return processInfo.find((p) => p.type === "browser")?.id;
}

/** The WebView2 browser that runs on `profile`, for when DevTools couldn't say. */
export function webviewPid(profile: string): number | undefined {
  const script = `Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
    Where-Object { $_.CommandLine -like '*${basename(profile)}*' -and $_.CommandLine -notlike '*--type=*' } |
    ForEach-Object ProcessId`;
  const { stdout } = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  return Number.parseInt(stdout, 10) || undefined;
}

/** By name too, in case Windows gave the pid to another program. */
function killTree(pid: number, image: string) {
  spawnSync("taskkill", ["/fi", `PID eq ${pid}`, "/fi", `IMAGENAME eq ${image}`, "/T", "/F"], { stdio: "ignore" });
}
