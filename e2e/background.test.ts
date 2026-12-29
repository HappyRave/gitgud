import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { launchApp } from "./app.ts";
import { GitServer } from "./git-server.ts";
import { guid, meta, scene, TestRepo } from "./repo.ts";

/** Seconds between background fetches here; `GITGUD_FETCH_EVERY=120` runs it at the real pace. */
const EVERY = Number(process.env.GITGUD_FETCH_EVERY ?? 4);
const EVERY_MS = EVERY * 1000;
const WAIT = { timeout: 15_000 };
/** A fetch is due within one pace; the rest is git, the radar's 1.5 s and this machine. */
const NEXT_FETCH = { timeout: EVERY_MS + 20_000 };

/** A bare repo on `server`, the teammate who fills it, and your clone of it. */
function shared(t: TestContext, remotes: string, server: GitServer, name: string, fill: (repo: TestRepo) => void) {
  const theirs = new TestRepo();
  t.after(() => theirs.remove());
  theirs.git("config", "user.name", "Ana");
  theirs.git("lfs", "install", "--local");
  fill(theirs);
  const bare = join(remotes, name);
  theirs.git("init", "-q", "--bare", "-b", "main", bare);
  theirs.git("remote", "add", "origin", bare);
  theirs.git("push", "-q", "-u", "origin", "main");
  const mine = new TestRepo().cloneFrom(bare);
  t.after(() => mine.remove());
  mine.git("remote", "set-url", "origin", server.url(name));
  return { theirs, mine };
}

test("the shown repo is looked after in the background, and only that one", async (t) => {
  const remotes = mkdtempSync(join(tmpdir(), "gitgud-e2e-remote-"));
  t.after(() => rmSync(remotes, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }));
  const server = await GitServer.start(remotes);
  t.after(() => server.stop());

  const game = shared(t, remotes, server, "game.git", (repo) =>
    repo
      .write(".gitattributes", "*.png filter=lfs diff=lfs merge=lfs -text\n*.unity filter=lfs diff=lfs merge=lfs -text\n")
      .write(".gitignore", "/Library/\n")
      .write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 2022.3.0f1\n")
      .write(
        "ProjectSettings/EditorBuildSettings.asset",
        `EditorBuildSettings:\n  m_Scenes:\n  - enabled: 1\n    path: Assets/Scenes/Main.unity\n    guid: ${guid(1)}\n`,
      )
      .write("Assets/Scenes/Main.unity", scene([3]))
      .write("Assets/Scenes/Main.unity.meta", meta(1))
      .write("Assets/Scenes/Cave.unity", scene([8]))
      .write("Assets/Scenes/Cave.unity.meta", meta(2))
      .write("Assets/Hull.png", "hull pixels")
      .write("Assets/Hull.png.meta", meta(3))
      .write("Assets/Rock.png", "rock pixels")
      .write("Assets/Rock.png.meta", meta(8))
      .write("Assets/Door.png", "door pixels")
      .write("Assets/Door.png.meta", meta(9))
      .commitAll("game project"),
  );
  const tools = shared(t, remotes, server, "tools.git", (repo) => repo.write("a.txt", "a\n").commitAll("tools init"));
  server.locks.set("game.git", [{ path: "Assets/Rock.png", owner: "ana" }]);

  const app = await launchApp({ GITGUD_FETCH_EVERY: String(EVERY) });
  t.after(() => app.close());
  const { page } = app;
  const library = page.getByRole("region", { name: "Repositories" });
  await library.waitFor(WAIT);
  await page.evaluate(
    async (paths) => {
      const { invoke } = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: unknown) => Promise<unknown> } })
        .__TAURI_INTERNALS__;
      await invoke("library_mutate", {
        op: { kind: "addRepos", entries: paths.map(([name, path]) => ({ name, path, folderPath: "" })) },
      });
    },
    [
      ["game", game.mine.path],
      ["tools", tools.mine.path],
    ],
  );
  await page.reload();
  await library.waitFor(WAIT);
  const tabs = page.getByRole("tablist", { name: "Repositories" });
  const open = async (name: string, commit: string) => {
    const filter = page.getByLabel("Filter repositories");
    await filter.fill(name);
    // Enter opens the first repo listed: the Library may still be loading them.
    await library.getByText(name, { exact: true }).waitFor(WAIT);
    await filter.press("Enter");
    await page.getByRole("option").filter({ hasText: commit }).waitFor(WAIT);
  };
  const showLibrary = () => tabs.getByRole("tab", { name: /Library/ }).click();
  await open("tools", "tools init");
  await showLibrary();
  await open("game", "game project");
  const gameShown = Date.now();

  await t.test("the server's LFS locks show", async () => {
    await page.getByTitle("Assets/Rock.png · ana").waitFor(WAIT);
  });

  await t.test("a scene opened in Unity is offered, and following it downloads its files", async () => {
    await page.keyboard.press("Control+K");
    const command = page.getByPlaceholder(/Type a command/);
    await command.fill("LFS downloads");
    await command.press("Enter");
    const keep = page.getByRole("button", { name: /Keep only what I use/ });
    await keep.click(WAIT);
    await keep.waitFor({ state: "detached", timeout: 30_000 });
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal(game.mine.isPointer("Assets/Hull.png"), false);
    assert.equal(game.mine.isPointer("Assets/Rock.png"), true);

    const asked = Date.now();
    game.mine.write(
      "Library/LastSceneManagerSetup.txt",
      "sceneSetups:\n- path: Assets/Scenes/Cave.unity\n  isLoaded: 1\n  isActive: 1\n",
    );
    const offer = page.getByRole("alert", { name: "LFS heads-up" });
    await offer.getByText("You opened Cave in Unity").waitFor(WAIT);
    t.diagnostic(`scene offered after ${Date.now() - asked} ms`);
    assert.equal(game.mine.isPointer("Assets/Rock.png"), true, "an offer downloads nothing");
    await offer.getByRole("button", { name: "Follow Cave" }).click();
    await offer.waitFor({ state: "detached", ...WAIT });
    await until(() => cameDown(game.mine, "Assets/Rock.png"), "Rock.png came down");
  });

  await t.test("a followed scene that uses a new file gets it at once", async () => {
    assert.equal(game.mine.isPointer("Assets/Door.png"), true);
    game.mine.write("Assets/Scenes/Main.unity", scene([3, 9]));
    await until(() => cameDown(game.mine, "Assets/Door.png"), "Door.png came down");
  });

  await t.test("a teammate's push shows, warns about the file you both changed, and reads the locks again", async () => {
    game.mine.write("Assets/Hull.png", "my hull pixels");
    server.locks.get("game.git")!.push({ path: "Assets/Door.png", owner: "ana" });
    game.theirs.write("Assets/Hull.png", "ana's hull pixels").commitAll("repaint the hull");
    game.theirs.git("push", "-q", "origin", "main");

    const row = page.getByRole("option").filter({ hasText: "repaint the hull" });
    await row.waitFor(NEXT_FETCH);
    const warning = page.getByRole("alert", { name: "Overlap heads-up" });
    await warning.getByText(/Hull\.png/).first().waitFor(WAIT);
    await page.getByTitle("Assets/Door.png · ana").waitFor(WAIT);
    assert.equal(server.times("tools.git", "fetch", gameShown).length, 0, "the hidden repo was fetched");
  });

  await t.test("switching tabs moves the background work to the other repo", async () => {
    tools.theirs.write("b.txt", "b\n").commitAll("pushed to tools");
    tools.theirs.git("push", "-q", "origin", "main");
    await tabs.getByRole("tab", { name: /tools/ }).click();
    const switched = Date.now();
    await page.getByRole("option").filter({ hasText: "pushed to tools" }).waitFor(NEXT_FETCH);
    const first = server.times("tools.git", "fetch", switched)[0] - switched;
    t.diagnostic(`first fetch ${first} ms after the tab was shown`);
    assert.ok(first > EVERY_MS * 0.9, `fetched ${first} ms after it was shown`);
    assert.equal(server.times("game.git", "fetch", switched + 1000).length, 0, "the hidden repo was fetched");
  });

  await t.test("a server that goes away is tried again, without an error on screen", async () => {
    server.down = true;
    await until(() => server.times("tools.git", "refused").length > 0, "a fetch while the server is down", EVERY_MS + 20_000);
    await page.waitForTimeout(1000);
    assert.deepEqual(await page.getByRole("alert").allInnerTexts(), []);
    server.down = false;
    tools.theirs.write("c.txt", "c\n").commitAll("pushed once back");
    tools.theirs.git("push", "-q", "origin", "main");
    await page.getByRole("option").filter({ hasText: "pushed once back" }).waitFor(NEXT_FETCH);
  });

  await t.test("fetches keep their pace, and stop on the Library tab", async () => {
    const from = server.hits.length;
    await until(() => server.hits.slice(from).some((h) => h.what === "fetch"), "another fetch", EVERY_MS + 20_000);
    // When gitgud started them: git can take seconds to reach the server on a busy machine.
    const at = await page.evaluate(async () => {
      const { invoke } = (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string) => Promise<unknown> } })
        .__TAURI_INTERNALS__;
      const jobs = (await invoke("jobs_list")) as { title: string; startedAt: number | null }[];
      return jobs
        .flatMap((j) => (j.title === "Auto fetch" && j.startedAt ? [j.startedAt] : []))
        .sort((a, b) => a - b)
        .slice(-2);
    });
    t.diagnostic(`two fetches ${at[1] - at[0]} ms apart`);
    assert.ok(at[1] - at[0] > EVERY_MS * 0.9, `${at[1] - at[0]} ms apart`);

    await showLibrary();
    await page.waitForTimeout(2000);
    const quiet = server.hits.length;
    await page.waitForTimeout(EVERY_MS * 1.5);
    assert.deepEqual(server.hits.slice(quiet), [], "nothing is asked with no repo shown");
  });
});

/** Whether the LFS file at `rel` is there: git deletes its pointer a moment before the file is written. */
function cameDown(repo: TestRepo, rel: string): boolean {
  try {
    return !repo.isPointer(rel);
  } catch (err) {
    if ((err as NodeJS.ErrnoException).code === "ENOENT") {
      return false;
    }
    throw err;
  }
}

async function until(ok: () => boolean, what: string, timeout = 30_000) {
  const end = Date.now() + timeout;
  while (!ok()) {
    assert.ok(Date.now() < end, `${what} within ${timeout} ms`);
    await new Promise((r) => setTimeout(r, 50));
  }
}
