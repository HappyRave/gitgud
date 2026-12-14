import { appendFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { devVersion, isDev } from "./semver.ts";
import { CHANGELOG, commitCount, fail, fileVersion, releaseTags } from "./sh.ts";

// The workflows' decisions, written to $GITHUB_OUTPUT. Tags must be fetched first.
function output(values: Record<string, string>) {
  const lines = Object.entries(values).map(([k, v]) => `${k}=${v}`);
  console.log(lines.join("\n"));
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${lines.join("\n")}\n`);
  }
}

const [what] = process.argv.slice(2);
if (what === "release") {
  // A push to main releases when the version files hold a version that has no tag yet.
  const version = fileVersion();
  const release = !isDev(version) && !releaseTags().includes(version);
  if (release && !existsSync(join(CHANGELOG, `${version}.md`))) {
    fail(`main holds unreleased ${version} but docs/changelog/${version}.md is missing`);
  }
  output({ version, release: String(release) });
} else if (what === "dev") {
  const version = devVersion(fileVersion(), releaseTags(), commitCount());
  if (!existsSync(join(CHANGELOG, "dev", `${version}.md`))) {
    fail(`this commit has no notes for ${version}; start dev builds with pnpm dev-build --remote`);
  }
  output({ version });
} else {
  fail("usage: node scripts/release/ci.ts release|dev");
}
