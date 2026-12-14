import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { REPO } from "./changelog.ts";
import { args, out, tryOut } from "./sh.ts";

// One-time GitHub setup for the channels (docs/channels.md): the dev branch and the rulesets.
// Safe to run again: existing rulesets of the same name are updated, not duplicated.

export const RULESETS = [
  {
    name: "main: pull requests only",
    target: "branch",
    enforcement: "active",
    conditions: { ref_name: { include: ["refs/heads/main"], exclude: [] } },
    rules: [
      { type: "deletion" },
      { type: "non_fast_forward" },
      {
        type: "pull_request",
        parameters: {
          required_approving_review_count: 0,
          dismiss_stale_reviews_on_push: false,
          require_code_owner_review: false,
          require_last_push_approval: false,
          required_review_thread_resolution: false,
          allowed_merge_methods: ["merge"],
        },
      },
      { type: "required_status_checks", parameters: { strict_required_status_checks_policy: false, required_status_checks: [{ context: "checks" }] } },
    ],
  },
  {
    name: "dev: no rewrites",
    target: "branch",
    enforcement: "active",
    conditions: { ref_name: { include: ["refs/heads/dev"], exclude: [] } },
    rules: [{ type: "deletion" }, { type: "non_fast_forward" }],
  },
  {
    // A personal repo can't name GitHub Actions as a bypass actor, so creation stays open.
    name: "release tags: never moved",
    target: "tag",
    enforcement: "active",
    conditions: { ref_name: { include: ["refs/tags/v*"], exclude: ["refs/tags/v*-dev.*"] } },
    rules: [{ type: "update" }, { type: "deletion" }],
  },
];

function main() {
  const dryRun = args().flags.has("dry-run");
  const hasDev = tryOut("gh", ["api", `repos/${REPO}/branches/dev`, "--jq", ".name"]) === "dev";
  if (!hasDev) {
    const sha = out("gh", ["api", `repos/${REPO}/git/ref/heads/main`, "--jq", ".object.sha"]);
    console.log(`${dryRun ? "Would create" : "Creating"} dev at main (${sha.slice(0, 7)}).`);
    if (!dryRun) {
      out("gh", ["api", `repos/${REPO}/git/refs`, "-f", "ref=refs/heads/dev", "-f", `sha=${sha}`]);
    }
  }
  const existing = new Map(
    out("gh", ["api", `repos/${REPO}/rulesets`, "--jq", '.[] | "\\(.id)\\t\\(.name)"'])
      .split("\n")
      .filter(Boolean)
      .map((l) => {
        const [id, ...name] = l.split("\t");
        return [name.join("\t"), id] as const;
      }),
  );
  const dir = mkdtempSync(join(tmpdir(), "gitgud-rulesets-"));
  try {
    for (const rs of RULESETS) {
      const id = existing.get(rs.name);
      console.log(`${dryRun ? "Would " : ""}${id ? "update" : "create"} ruleset "${rs.name}".`);
      if (dryRun) {
        continue;
      }
      const file = join(dir, "ruleset.json");
      writeFileSync(file, JSON.stringify(rs));
      out("gh", ["api", "-X", id ? "PUT" : "POST", id ? `repos/${REPO}/rulesets/${id}` : `repos/${REPO}/rulesets`, "--input", file]);
    }
    if (!dryRun) {
      out("gh", ["api", "-X", "PATCH", `repos/${REPO}`, "-F", "allow_merge_commit=true", "-F", "delete_branch_on_merge=false"]);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  console.log(dryRun ? "Dry run: nothing changed." : "GitHub is set up for the channels.");
}

main();
