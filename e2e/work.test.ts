import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { isDeepStrictEqual } from "node:util";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";
import { countWork, traceDir, type Work } from "./work.ts";

/** What each action costs, each list sorted. A change that needs more raises it here, on purpose. */
const EXPECTED = {
  "open a repo": {
    git: ["diff", "lfs"],
    calls: [
      "graph_rows",
      "library_save_tabs",
      "open_repo",
      "refresh_repo",
      "repo_caches",
      "repo_composition",
      "repo_refs_extras",
      "repo_status_extras",
      "set_repo_shown",
      "staged_reversions",
    ],
  },
  "stage a file": {
    git: ["add", "diff"],
    calls: ["repo_status_extras", "staged_reversions", "worktree_mutate"],
  },
  commit: {
    git: ["commit", "diff"],
    calls: ["commit", "graph_rows", "repo_composition", "repo_refs_extras", "repo_status_extras", "staged_reversions"],
  },
  "check out a branch": {
    git: ["switch"],
    calls: [
      "branch_op",
      "graph_rows",
      "repo_composition",
      "repo_refs_extras",
      "repo_status_extras",
      "staged_reversions",
      "unity_check_open_assets",
    ],
  },
  "a file changed outside gitgud": {
    git: ["diff"],
    calls: ["graph_rows", "refresh_repo", "repo_composition", "repo_refs_extras", "repo_status_extras", "staged_reversions"],
  },
} satisfies Record<string, Work>;
type Action = keyof typeof EXPECTED;

async function measure(t: TestContext): Promise<Record<Action, Work>> {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("a.txt", "a\n").write("b.txt", "b\n").commitAll("first");
  repo.git("branch", "other");
  repo.write("a.txt", "a2\n");

  const dir = traceDir(t);
  const app = await launchApp({ GIT_TRACE2_EVENT: dir });
  t.after(() => app.close());
  const { page } = app;
  const library = page.getByRole("region", { name: "Repositories" });
  await library.waitFor();
  await page.evaluate(async (path) => {
    const invoke = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__.invoke;
    await invoke("library_mutate", { op: { kind: "addRepos", entries: [{ path, folderPath: "", name: "counted" }] } });
  }, repo.path);
  await page.reload();
  await library.getByText("counted", { exact: true }).waitFor();

  const count = countWork(page, dir);
  const did = {} as Record<Action, Work>;
  const act = async (name: Action, action: () => Promise<unknown>) => (did[name] = await count(action, EXPECTED[name]));
  const changes = page.getByRole("list", { name: "Changes" });

  await act("open a repo", async () => {
    await page.getByLabel("Filter repositories").fill("counted");
    await page.getByLabel("Filter repositories").press("Enter");
    await changes.waitFor();
  });
  await act("stage a file", async () => {
    await page.getByRole("button", { name: "Stage all (Changes)" }).click();
    await page.getByRole("list", { name: "Staged" }).waitFor();
  });
  await page.getByRole("textbox", { name: "Commit message" }).fill("Second commit");
  await act("commit", async () => {
    await page.getByRole("button", { name: "Commit 1 file" }).click();
    await page.locator(".subject .text", { hasText: "Second commit" }).waitFor();
  });
  await act("check out a branch", async () => {
    const branches = page.getByRole("region", { name: "Branches" });
    await branches.getByRole("button", { name: /other/ }).dblclick();
    await branches.locator('button[aria-current="true"]', { hasText: "other" }).waitFor();
  });
  await act("a file changed outside gitgud", async () => {
    repo.write("b.txt", "b2\n");
    await changes.getByTitle("b.txt", { exact: true }).waitFor();
  });
  return did;
}

// A slow machine adds refreshes now and then, as changes come too far apart to share one; a change
// in gitgud adds them every time. So each action has to match in one run of three.
test("the main actions start no more git commands and backend calls than they need", async (t) => {
  let left = Object.entries(EXPECTED) as [Action, Work][];
  for (let run = 1; run <= 3 && left.length > 0; run++) {
    let did: Record<Action, Work> | undefined;
    await t.test(`run ${run}`, async (t) => {
      did = await measure(t);
    });
    if (!did) {
      return;
    }
    const got = did;
    left = left.filter(([name, work]) => !isDeepStrictEqual(got[name], work));
    left.forEach(([name]) => t.diagnostic(`run ${run}, ${name}: ${JSON.stringify(got[name])}`));
    if (run === 3) {
      assert.deepEqual(Object.fromEntries(left.map(([name]) => [name, got[name]])), Object.fromEntries(left));
    }
  }
});
