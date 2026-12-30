import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isDev, isVersion } from "./semver.ts";

export const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const CHANGELOG = join(ROOT, "docs", "changelog");

/** Runs a program and returns its trimmed stdout; throws with its own message when it fails. */
export function out(cmd: string, args: readonly string[], env?: NodeJS.ProcessEnv): string {
  try {
    return execFileSync(cmd, args, { cwd: ROOT, encoding: "utf8", env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "pipe"] }).trim();
  } catch (e) {
    const err = e as { stderr?: string; stdout?: string; status?: number };
    throw new Error(`${cmd} ${args.join(" ")} failed (exit ${err.status}): ${(err.stderr || err.stdout || "").trim()}`);
  }
}

/** Stdout's non-empty lines, leading spaces kept (porcelain formats need them). */
export function lines(cmd: string, args: readonly string[]): string[] {
  return execFileSync(cmd, args, { cwd: ROOT, encoding: "utf8" })
    .split(/\r?\n/)
    .filter((l) => l.trim());
}

/** Like `out`, but a failure is `null` instead of an error. */
export function tryOut(cmd: string, args: readonly string[]): string | null {
  try {
    return out(cmd, args);
  } catch {
    return null;
  }
}

const STARTED = Date.now();
const timings: [string, number][] = [];

const seconds = (ms: number) => `${Math.round(ms / 1000)} s`;

/** Each step's time and the total since the script started, for comparing local and remote builds. */
export function timingReport(): string {
  const rows = timings.map(([what, ms]) => `  ${what.padEnd(28)} ${seconds(ms)}`);
  return ["== times", ...rows, `  ${"total".padEnd(28)} ${seconds(Date.now() - STARTED)}`].join("\n");
}

/** Runs a step with its output shown live. */
export function step(what: string, cmd: string, args: readonly string[], env?: NodeJS.ProcessEnv) {
  console.log(`== ${what}`);
  const begun = Date.now();
  const r = spawnSync(cmd, args, { cwd: ROOT, stdio: "inherit", env: { ...process.env, ...env }, shell: false });
  if (r.error) {
    throw new Error(`${what}: ${r.error.message}`);
  }
  if (r.status !== 0) {
    throw new Error(`${what} failed (exit ${r.status})`);
  }
  timings.push([what, Date.now() - begun]);
}

/** pnpm is a .cmd shim on Windows, which `spawn` can't start without a shell. */
export const PNPM: [string, string[]] = process.platform === "win32" ? ["cmd.exe", ["/d", "/s", "/c", "pnpm"]] : ["pnpm", []];

export function pnpm(what: string, args: readonly string[], env?: NodeJS.ProcessEnv) {
  step(what, PNPM[0], [...PNPM[1], ...args], env);
}

export function powershell(what: string, script: string, args: readonly string[] = [], env?: NodeJS.ProcessEnv) {
  // Windows PowerShell started from an Actions pwsh step can't load its own modules (Get-FileHash).
  const shell = process.env.GITHUB_ACTIONS ? "pwsh" : "powershell";
  step(what, shell, ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(ROOT, "scripts", script), ...args], env);
}

export function fileVersion(): string {
  return String(JSON.parse(readFileSync(join(ROOT, "src-tauri", "tauri.conf.json"), "utf8")).version);
}

/** Release versions with a `v` tag, as git sees them now. */
export function releaseTags(): string[] {
  return out("git", ["tag", "--list", "v*"])
    .split("\n")
    .map((t) => t.trim().replace(/^v/, ""))
    .filter((t) => isVersion(t) && !isDev(t));
}

export function devTags(): string[] {
  return out("git", ["tag", "--list", "v*-dev.*"])
    .split("\n")
    .map((t) => t.trim().replace(/^v/, ""))
    .filter((t) => isVersion(t) && isDev(t));
}

export function commitCount(rev = "HEAD"): number {
  return Number(out("git", ["rev-list", "--count", rev]));
}

/** Reads `--name value` / `--flag` arguments. */
export function args(argv = process.argv.slice(2)): { flags: Set<string>; values: Map<string, string>; rest: string[] } {
  const flags = new Set<string>();
  const values = new Map<string, string>();
  const rest: string[] = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (!a.startsWith("--")) {
      rest.push(a);
      continue;
    }
    const raw = a.slice(2);
    const eq = raw.indexOf("=");
    const name = eq === -1 ? raw : raw.slice(0, eq);
    const inline = eq === -1 ? undefined : raw.slice(eq + 1);
    if (inline !== undefined) {
      values.set(name, inline);
    } else if (i + 1 < argv.length && !argv[i + 1].startsWith("--") && VALUED.has(name)) {
      values.set(name, argv[++i]);
    } else {
      flags.add(name);
    }
  }
  return { flags, values, rest };
}

const VALUED = new Set(["version", "channel", "sha", "built-by", "notes", "keep"]);

export function runChecks(includeE2e = false) {
  step("cargo fmt", "cargo", ["fmt", "--all", "--check"]);
  step("cargo clippy", "cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
  step("cargo test", "cargo", ["test", "--workspace"]);
  pnpm("svelte-check", ["check"]);
  // A better run raises the floor in vite.config.ts, which would leave the release a changed file.
  pnpm("vitest and coverage", ["coverage", "--coverage.thresholds.autoUpdate=false"]);
  pnpm("site check", ["--dir", "site", "check"]);
  pnpm("site test", ["--dir", "site", "test"]);
  if (includeE2e) {
    pnpm("e2e", ["e2e"]);
  }
}

export function fail(message: string): never {
  console.error(`error: ${message}`);
  process.exit(1);
}
