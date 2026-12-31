import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { TestContext } from "node:test";
import type { Page, Request } from "playwright-core";
import { until } from "./wait.ts";

const QUIET_MS = 1000;
/** Run on timers of their own. */
const TIMED_CALLS = new Set(["vitals", "git_latest"]);
/** Timers again, and background upkeep that is skipped or done again depending on what else runs. */
const UNCOUNTED_GIT = new Set(["--version", "ls-remote", "commit-graph", "update-index"]);

export interface Work {
  /** The git commands gitgud started; not those git started itself. */
  git: string[];
  /** The backend commands the page called. */
  calls: string[];
}

/** A folder for `GIT_TRACE2_EVENT`: each git process writes a file there. */
export function traceDir(t: TestContext): string {
  const dir = mkdtempSync(join(tmpdir(), "gitgud-e2e-trace-"));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }));
  return dir;
}

/** `null` for a process git started, undefined while it can't be told yet. */
function traced(file: string): { name: string | null; done: boolean } | undefined {
  const events = readFileSync(file, "utf8")
    .split("\n")
    .slice(0, -1)
    .map((line) => JSON.parse(line) as { event: string; sid: string; argv?: string[] });
  const start = events.find((e) => e.event === "start");
  if (!start?.argv) {
    return undefined;
  }
  const args = start.argv.slice(1);
  while (args[0] === "-c" || args[0] === "-C" || (args[0]?.startsWith("--") && args[0] !== "--version")) {
    args.splice(0, args[0].startsWith("--") ? 1 : 2);
  }
  return { name: start.sid.includes("/") ? null : args[0], done: events.some((e) => e.event === "atexit") };
}

/** Counts what actions make gitgud do. `dir` is the `GIT_TRACE2_EVENT` the app was started with. */
export function countWork(page: Page, dir: string) {
  const calls: string[] = [];
  const pending = new Set<Request>();
  page.on("request", (r) => {
    const name = r.method() === "POST" && new URL(r.url()).hostname === "ipc.localhost" ? decodeURIComponent(new URL(r.url()).pathname.slice(1)) : "";
    if (name && !name.startsWith("plugin:") && !TIMED_CALLS.has(name)) {
      calls.push(name);
      pending.add(r);
    }
  });
  page.on("requestfinished", (r) => pending.delete(r));
  page.on("requestfailed", (r) => pending.delete(r));

  const seen = new Set<string>();
  const read = () => {
    const files = readdirSync(dir).filter((f) => !seen.has(f));
    const traces = files.map((f) => traced(join(dir, f)));
    const git = traces.flatMap((p) => (p?.name && !UNCOUNTED_GIT.has(p.name) ? [p.name] : [])).sort();
    return { work: { git, calls: [...calls].sort() }, files, busy: pending.size > 0 || traces.some((p) => !p?.done) };
  };

  const quiet = async () => {
    let last = "";
    let since = Date.now();
    await until(() => {
      const { work, busy } = read();
      const now = JSON.stringify(work);
      if (busy || now !== last) {
        last = now;
        since = Date.now();
      }
      return Date.now() - since > QUIET_MS;
    }, "gitgud goes quiet");
  };

  /** What `action` did, each list sorted, once it did as much as `expected` and gitgud went quiet. */
  return async (action: () => Promise<unknown>, expected: Work): Promise<Work> => {
    await quiet();
    read().files.forEach((f) => seen.add(f));
    calls.length = 0;
    await action();
    const enough = () => {
      const { git, calls } = read().work;
      return git.length >= expected.git.length && calls.length >= expected.calls.length;
    };
    const end = Date.now() + 10_000;
    while (!enough() && Date.now() < end) {
      await new Promise((r) => setTimeout(r, 50));
    }
    await quiet();
    return read().work;
  };
}
