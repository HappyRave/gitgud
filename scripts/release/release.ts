import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { absoluteImages, frontMatter, imagePaths, REPO, summaryOf, withFrontMatter } from "./changelog.ts";
import { compare, isDev, parse } from "./semver.ts";
import { args, CHANGELOG, fail, fileVersion, lines, out, pnpm, releaseTags, ROOT, step } from "./sh.ts";

export const VERSION_FILES = [
  "package.json",
  "src-tauri/tauri.conf.json",
  "src-tauri/Cargo.toml",
  "crates/gitgud-git/Cargo.toml",
  "crates/gitgud-media/Cargo.toml",
  "crates/gitgud-unity/Cargo.toml",
  "crates/gitgud-core/Cargo.toml",
  "crates/gitgud-cli/Cargo.toml",
];

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** `text` with its first `version` line (the package's own) moved from `from` to `to`; null when it has none. */
export function bumpVersion(text: string, from: string, to: string): string | null {
  const pattern = new RegExp(`^(\\s*"?version"?\\s*[:=]\\s*")${escape(from)}"`, "m");
  return pattern.test(text) ? text.replace(pattern, `$1${to}"`) : null;
}

/** Why the release notes can't ship, if they can't. */
export function notesProblems(body: string, exists: (path: string) => boolean): string[] {
  const problems: string[] = [];
  if (!summaryOf(body)) {
    problems.push("no summary paragraph (the first plain paragraph is the update popup's text)");
  }
  for (const img of imagePaths(body)) {
    if (!exists(img)) {
      problems.push(`missing image docs/changelog/${img}`);
    }
  }
  return problems;
}

function main() {
  const { flags, values, rest } = args();
  const version = values.get("version") ?? rest[0] ?? fail("usage: pnpm release <x.y.z> [--hotfix] [--skip-checks] [--dry-run]");
  const hotfix = flags.has("hotfix");
  parse(version);
  if (isDev(version)) {
    fail("a release version has no -dev part");
  }
  const current = fileVersion();
  if (compare(version, current) <= 0) {
    fail(`${version} is not newer than the current ${current}`);
  }
  const branch = out("git", ["rev-parse", "--abbrev-ref", "HEAD"]);
  if (hotfix ? !branch.startsWith("hotfix/") : branch !== "dev") {
    fail(hotfix ? `a hotfix releases from a hotfix/<name> branch, not '${branch}'` : `release from dev, not '${branch}'`);
  }
  if (lines("git", ["status", "--porcelain"]).length) {
    fail("the working tree isn't clean; commit or stash first");
  }
  step("git fetch", "git", ["fetch", "--quiet", "--tags", "origin"]);
  if (!hotfix && out("git", ["rev-parse", "HEAD"]) !== out("git", ["rev-parse", "origin/dev"])) {
    fail("dev isn't in sync with origin/dev; pull or push first");
  }
  if (releaseTags().includes(version)) {
    fail(`v${version} already exists`);
  }
  for (const f of VERSION_FILES) {
    if (bumpVersion(readFileSync(join(ROOT, f), "utf8"), current, version) === null) {
      fail(`${f} doesn't hold version ${current}`);
    }
  }
  const next = join(CHANGELOG, "next.md");
  if (!existsSync(next)) {
    fail("docs/changelog/next.md is missing: the release notes are written there as work lands");
  }
  const body = frontMatter(readFileSync(next, "utf8")).body;
  const problems = notesProblems(body, (p) => existsSync(join(CHANGELOG, p)));
  if (problems.length) {
    fail(`the release notes aren't ready:\n- ${problems.join("\n- ")}`);
  }
  console.log(`Preparing release ${current} -> ${version}`);
  if (flags.has("dry-run")) {
    console.log("Dry run: preflight passed, nothing changed.");
    return;
  }
  if (!flags.has("skip-checks")) {
    step("cargo fmt", "cargo", ["fmt", "--all", "--check"]);
    step("cargo clippy", "cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
    step("cargo test", "cargo", ["test", "--workspace"]);
    pnpm("svelte-check", ["check"]);
    pnpm("vitest", ["vitest", "run"]);
  }

  writeFileSync(next, withFrontMatter({ date: new Date().toISOString().slice(0, 10) }, body));
  renameSync(next, join(CHANGELOG, `${version}.md`));
  for (const f of VERSION_FILES) {
    writeFileSync(join(ROOT, f), bumpVersion(readFileSync(join(ROOT, f), "utf8"), current, version)!);
  }
  step("cargo update (workspace versions)", "cargo", ["update", "--workspace", "--quiet"]);
  step("git add", "git", ["add", "--", ...VERSION_FILES, "Cargo.lock", "docs/changelog"]);
  step("git commit", "git", ["commit", "--quiet", "-m", `Release v${version}`]);
  step("git push", "git", ["push", "--quiet", "-u", "origin", branch]);

  mkdirSync(join(ROOT, "target"), { recursive: true });
  const prBody = join(ROOT, "target", `release-${version}.md`);
  writeFileSync(
    prBody,
    `${absoluteImages(body, branch)}\n\n---\n\nMerging this releases **v${version}**: the Release workflow builds it from \`main\`, tags the merge commit and publishes it.\n`,
  );
  step("open the release PR", "gh", [
    "pr", "create", "-R", REPO, "--base", "main", "--head", branch, "--title", `Release v${version}`, "--body-file", prBody,
  ]);
  if (hotfix) {
    console.log("After merging: git checkout dev && git merge origin/main && git push (brings the hotfix into dev).");
  }
}

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  main();
}
