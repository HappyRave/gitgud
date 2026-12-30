import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, signingEnv } from "./build.ts";
import { frontMatter, itemsOf, REPO, summaryOf, withFrontMatter } from "./changelog.ts";
import { publish } from "./publish.ts";
import { devVersion, newest } from "./semver.ts";
import { args, CHANGELOG, commitCount, devTags, fail, fileVersion, lines, out, pnpm, releaseTags, step, timingReport, tryOut } from "./sh.ts";

const DEV_DIR = join(CHANGELOG, "dev");
const NEXT = join(DEV_DIR, "next.md");

/** Commit subjects worth listing in a dev build's draft notes. */
export function draftItems(subjects: readonly string[]): string[] {
  return subjects
    .map((s) => s.trim())
    .filter((s) => s && !/^(Dev build |Release v|Merge (branch|pull request|remote-tracking))/.test(s));
}

export function draftNotes(items: readonly string[], headline: string): string {
  const list = items.length ? items.map((i) => `- ${i}`).join("\n") : "- (nothing since the last dev build)";
  return `${headline ? `${headline}\n\n` : ""}${list}\n`;
}

/** Why the nightly has no dev build to make from `head`, `null` when it has one. */
export function nightlySkips(head: string, tested: string, items: readonly string[]): string | null {
  if (head !== tested) {
    return `dev moved on to ${head} while ${tested} was tested`;
  }
  return items.length ? null : "nothing new since the last dev build";
}

function since(): string | null {
  const reachable = (v: string) => tryOut("git", ["merge-base", "--is-ancestor", `v${v}`, "HEAD"]) !== null;
  const pick = newest([...devTags(), ...releaseTags()].filter(reachable));
  return pick ? `v${pick}` : null;
}

function preflight() {
  if (out("git", ["rev-parse", "--abbrev-ref", "HEAD"]) !== "dev") {
    fail("dev builds come from the dev branch");
  }
  const dirty = lines("git", ["status", "--porcelain", "--untracked-files=all"]).filter(
    (l) => l.slice(3) !== "docs/changelog/dev/next.md",
  );
  if (dirty.length) {
    fail(`the working tree isn't clean:\n${dirty.join("\n")}`);
  }
  step("git fetch", "git", ["fetch", "--quiet", "--tags", "origin"]);
  if (tryOut("git", ["merge-base", "--is-ancestor", "origin/dev", "HEAD"]) === null) {
    fail("dev is behind origin/dev; pull first");
  }
}

function checks(e2e: boolean) {
  step("cargo fmt", "cargo", ["fmt", "--all", "--check"]);
  step("cargo clippy", "cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
  step("cargo test", "cargo", ["test", "--workspace"]);
  pnpm("svelte-check", ["check"]);
  pnpm("vitest", ["vitest", "run"]);
  if (e2e) {
    pnpm("e2e", ["e2e"]);
  }
}

async function main() {
  const { flags, values } = args();
  const local = flags.has("local");
  const remote = flags.has("remote");
  const nightly = flags.has("nightly");
  const dryRun = flags.has("dry-run");
  if (local === remote) {
    fail("say where to build: pnpm dev-build --local, or pnpm dev-build --remote (add --dry-run to only check)");
  }
  if (nightly && (local || !values.has("sha"))) {
    fail("a nightly needs --remote and --sha <the commit tested>");
  }
  preflight();
  const from = since();
  const items = draftItems(out("git", ["log", "--reverse", "--format=%s", ...(from ? [`${from}..HEAD`] : ["-20"])]).split("\n"));
  if (nightly) {
    const skipped = nightlySkips(out("git", ["rev-parse", "HEAD"]), values.get("sha") ?? "", items);
    if (skipped) {
      console.log(`No dev build tonight: ${skipped}.`);
      return;
    }
  }
  const version = devVersion(fileVersion(), releaseTags(), commitCount() + 1);
  console.log(`Dev build ${version} (${local ? "local" : "remote"})`);

  if (!existsSync(NEXT)) {
    mkdirSync(DEV_DIR, { recursive: true });
    writeFileSync(NEXT, draftNotes(items, values.get("notes") ?? ""));
    // Nobody is there to read a nightly's.
    if (!nightly) {
      fail(`drafted ${NEXT} from the commits since ${from ?? "the start"}. Read it, edit it, run again.`);
    }
  }
  const body = frontMatter(readFileSync(NEXT, "utf8")).body;
  if (!summaryOf(body) && itemsOf(body).length === 0) {
    fail(`${NEXT} is empty`);
  }
  if (local) {
    signingEnv();
  }
  if (dryRun) {
    console.log(`Dry run: preflight passed; would commit docs/changelog/dev/${version}.md and build it ${local ? "here" : "on GitHub Actions"}.`);
    return;
  }
  if (local) {
    checks(flags.has("e2e"));
  }

  // The build reads the notes from the work tree (What's new), so they are written first; nothing is
  // committed or pushed until the build has worked, and a failure before that puts next.md back.
  const original = readFileSync(NEXT, "utf8");
  const target = join(DEV_DIR, `${version}.md`);
  let undo: (() => void) | null = () => {
    writeFileSync(NEXT, original);
    rmSync(target, { force: true });
    console.error(`${version}'s notes are back in ${NEXT}; nothing was committed or pushed.`);
  };
  process.on("exit", () => undo?.());
  writeFileSync(target, withFrontMatter({ date: new Date().toISOString().slice(0, 10), built: local ? "locally" : "actions" }, body));
  rmSync(NEXT);
  if (local) {
    build(version);
  }
  step("git commit", "git", ["add", "--", "docs/changelog/dev"]);
  step("git commit", "git", ["commit", "--quiet", "-m", `Dev build ${version}`]);
  const depth = Number(version.split("-dev.")[1]);
  if (commitCount() !== depth) {
    out("git", ["reset", "--quiet", "HEAD~1"]);
    fail(`the notes commit was ${commitCount() + 1} deep, not ${depth}; it was taken back`);
  }
  undo = null;
  step("git push", "git", ["push", "--quiet", "origin", "dev"]);
  const sha = out("git", ["rev-parse", "HEAD"]);

  if (remote) {
    step("start the Dev build workflow", "gh", ["workflow", "run", "dev.yml", "-R", REPO, "--ref", "dev", "-f", `sha=${sha}`]);
    console.log(`Building ${version} on GitHub Actions: https://github.com/${REPO}/actions/workflows/dev.yml`);
    return;
  }
  const publishing = Date.now();
  await publish(version, sha, "locally");
  console.log(`${timingReport()}\n  (publish ${Math.round((Date.now() - publishing) / 1000)} s, in the total)`);
}

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  await main();
}
