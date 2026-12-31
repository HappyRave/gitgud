import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { launchApp } from "./app.ts";
import { TestRepo } from "./repo.ts";

const WAIT = { timeout: 30_000 };
const CLI_BIN = join(import.meta.dirname, "..", "target", "debug", process.platform === "win32" ? "gitgud-cli.exe" : "gitgud-cli");

function runCli(repoPath: string, args: string[]): string {
  assert.ok(existsSync(CLI_BIN), "no debug gitgud-cli: `pnpm e2e` builds it");
  return execFileSync(CLI_BIN, ["--repo", repoPath, "--json", ...args], { cwd: repoPath, encoding: "utf8" });
}

test("agent proposal inbox review, feedback, approval, and stacked branches", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("main.txt", "base\n").commitAll("base");
  repo.git("checkout", "-q", "-b", "stack-a");
  repo.write("a.txt", "a\n").commitAll("stack level a");
  repo.git("checkout", "-q", "-b", "stack-b");
  repo.write("b.txt", "b\n").commitAll("stack level b");

  // Create an isolated hidden-ref agent proposal via gitgud-cli.
  repo.write("agent.txt", "proposed line\n");
  const raw = runCli(repo.path, ["propose", "-m", "feat: agent patch", "--why", "tests pass", "--agent", "claude", "--path", "agent.txt"]);
  const created = JSON.parse(raw) as { id: string; status: string };
  assert.equal(created.status, "pending");

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;

  // Sidebar displays Stacked branches and Inbox sections.
  await page.getByRole("region", { name: "Stacks" }).getByText("stack-b", { exact: false }).waitFor(WAIT);
  const inbox = page.getByRole("region", { name: "Inbox" });
  await inbox.waitFor(WAIT);
  await inbox.getByRole("button", { name: /feat: agent patch/ }).click();

  const review = page.getByRole("region", { name: "Proposal review" });
  await review.waitFor(WAIT);

  // Request changes first and confirm persisted status.
  await page.getByLabel("Change request feedback").fill("add edge test");
  await review.getByRole("button", { name: "Request changes" }).click();
  await review.getByLabel("Review comments").getByText("add edge test", { exact: true }).waitFor(WAIT);

  // Approving stages the file and fills in the commit message.
  const subject = () => repo.git("log", "-1", "--format=%s").trim();
  const staged = () => repo.git("diff", "--cached", "--name-only").trim();
  await page.getByLabel("Proposal commit message").fill("feat: reviewed agent patch");
  await review.getByRole("button", { name: "Approve", exact: true }).click();
  await page.getByRole("status").getByText(/Proposal approved and staged/i).waitFor(WAIT);
  const message = page.getByRole("textbox", { name: "Commit message" });
  await message.waitFor(WAIT);
  assert.equal(await message.inputValue(), "feat: reviewed agent patch");
  assert.equal(staged(), "agent.txt");
  assert.equal(subject(), "stack level b");

  // Undo unstages it, empties the message and puts the proposal back in the Inbox.
  await message.press("Escape");
  await page.keyboard.press("Control+z");
  await inbox.getByRole("button", { name: /feat: agent patch/ }).click(WAIT);
  await review.waitFor(WAIT);
  assert.equal(staged(), "");

  // Ticked, it commits onto stack-b right away.
  await page.getByLabel("Proposal commit message").fill("feat: reviewed agent patch");
  await review.getByRole("checkbox", { name: "Commit right away" }).check();
  await review.getByRole("button", { name: "Approve & commit" }).click();
  await page.getByRole("status").getByText(/Proposal approved and committed/i).waitFor(WAIT);
  assert.equal(subject(), "feat: reviewed agent patch");
});

test("a proposal's long diff stays below its message and files", async (t) => {
  const repo = new TestRepo();
  t.after(() => repo.remove());
  repo.write("main.txt", "base\n").commitAll("base");
  repo.write("long.txt", "a proposed line\n".repeat(300));
  runCli(repo.path, ["propose", "-m", "feat: long file", "--agent", "claude", "--path", "long.txt"]);

  const app = await launchApp({ GITGUD_OPEN: repo.path });
  t.after(() => app.close());
  const { page } = app;
  await page.getByRole("region", { name: "Inbox" }).getByRole("button", { name: /feat: long file/ }).click(WAIT);

  const review = page.getByRole("region", { name: "Proposal review" });
  await review.getByText("a proposed line").first().waitFor(WAIT);
  const files = await review.getByRole("list", { name: "Proposed files" }).boundingBox();
  const diff = await review.locator(".diff-wrap").boundingBox();
  assert.ok(files && diff);
  assert.ok(files.y + files.height <= diff.y + 1, `files end at ${files.y + files.height}, the diff starts at ${diff.y}`);
});
