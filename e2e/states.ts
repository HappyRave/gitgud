import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "playwright-core";
import { TestRepo } from "./repo.ts";

/**
 * Repository states the pixel tests (icons, centring) run in, so every look a button can take is on
 * screen at least once: counts, lit and outlined Pull / Push, Publish, key hints.
 */
export interface State {
  name: string;
  /** The toolbar buttons whose icons must sit within a quarter pixel of their labels. */
  toolbar: string[];
  /** How many labelled buttons the centring test must at least measure. */
  least: number;
  make(): { path: string; remove(): void };
  /** Runs once the window shows the working copy. */
  settle(page: Page): Promise<void>;
}

/** Gives the page 1280 × 800 at any scale: a real window is narrower there, and folds its labels. */
export async function desktopSize(page: Page): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 0, mobile: false });
  await page.waitForFunction(() => innerWidth === 1280);
  // The folded labels open over 260 ms.
  await page.waitForTimeout(500);
}

/** No upstream: Publish, an uncommitted change. */
const unpublished: State = {
  name: "unpublished",
  toolbar: ["Fetch", "Pull", "Publish", "Stash…"],
  least: 3,
  make() {
    const repo = new TestRepo();
    repo.write("a.txt", "a\n").commitAll("first commit");
    repo.write("a.txt", "a changed\n");
    return repo;
  },
  async settle() {},
};

/** One commit to push, two to pull (Pull lit with ↓2, Push outlined with ↑1, the counts on the branch
 *  pill), and Undo showing its key after staging. */
const diverged: State = {
  name: "diverged",
  toolbar: ["Fetch", "Pull", "Push", "Stash…"],
  least: 3,
  make() {
    const repo = new TestRepo();
    const remotes = mkdtempSync(join(tmpdir(), "gitgud-e2e-remote-"));
    const other = new TestRepo();
    try {
      repo.write("a.txt", "a\n").commitAll("first commit");
      const bare = join(remotes, "origin.git");
      repo.git("clone", "-q", "--bare", ".", bare);
      repo.git("remote", "add", "origin", bare);
      repo.git("fetch", "-q", "origin");
      repo.git("branch", "-q", "--set-upstream-to=origin/main");

      other.git("remote", "add", "origin", bare);
      other.git("fetch", "-q", "origin");
      other.git("checkout", "-q", "-B", "main", "origin/main");
      other.write("b.txt", "b\n").commitAll("theirs one").write("c.txt", "c\n").commitAll("theirs two");
      other.git("push", "-q", "origin", "main");

      repo.write("d.txt", "d\n").commitAll("mine");
      repo.git("fetch", "-q", "origin");
      repo.write("a.txt", "a changed\n");
    } finally {
      other.remove();
    }
    return {
      path: repo.path,
      remove() {
        repo.remove();
        rmSync(remotes, { recursive: true, force: true });
      },
    };
  },
  async settle(page) {
    await page.getByRole("button", { name: "Stage all (Changes)" }).click();
    await page.getByRole("button", { name: /^Undo: / }).waitFor({ timeout: 10_000 });
  },
};

/** A dialog open over the window: its Cancel with Esc and its action with ⏎. Only the dialog's buttons
 *  are on top, so only they are measured. */
const dialog: State = {
  name: "dialog",
  toolbar: [],
  least: 2,
  make: unpublished.make,
  async settle(page) {
    await page.getByTitle("Stash uncommitted changes").click();
    await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).waitFor({ timeout: 10_000 });
  },
};

export const STATES = [unpublished, diverged, dialog];
