import assert from "node:assert/strict";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import type { Page } from "playwright-core";
import { manifest, type Manifest } from "../scripts/release/publish.ts";
import { isDev } from "../scripts/release/semver.ts";
import { launchApp } from "./app.ts";
import { DEV_EXE, INSTALLER, RUNNING, sign } from "./updater-build.ts";

const NEXT_DEV = "9.0.0-dev.3";
const OLD_RELEASE = "8.9.0";
const NEW_RELEASE = "9.0.0";
/** How the updater starts the real installer: passive, as an update, gitgud started again after. */
const INSTALLER_ARGS = "/P /UPDATE /R /ARGS";

type Channel = "release" | "dev";

/** A local stand-in for GitHub: a manifest per channel, as `publish.ts` writes it, and signed installers. */
async function channels(t: TestContext, serves: Record<Channel, string>) {
  const dir = mkdtempSync(join(tmpdir(), "gitgud-updater-"));
  const signatures = new Map<string, string>();
  const heads = { ...serves };
  const downloads: string[] = [];
  const installer = { bytes: readFileSync(INSTALLER) };
  const server = createServer((req, res) => {
    const [, kind, name] = (req.url ?? "").split("/");
    if (kind === "installer") {
      downloads.push(name);
      res.end(installer.bytes);
    } else if (kind === "release" || kind === "dev") {
      res.setHeader("content-type", "application/json");
      res.end(JSON.stringify(head(heads[kind])));
    } else {
      res.writeHead(404).end();
    }
  });
  await new Promise<void>((up) => server.listen(0, "127.0.0.1", up));
  t.after(() => {
    server.close();
    rmSync(dir, { recursive: true, force: true });
  });
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;

  function head(version: string): Manifest {
    const notes = { date: null, summary: `What ${version} brings.`, items: [], body: "", built: null };
    const m = manifest({ version, channel: isDev(version) ? "dev" : "release", ...notes }, signatures.get(version)!, new Date());
    m.platforms["windows-x86_64"].url = `${url}/installer/${version}`;
    return m;
  }

  function serve(channel: Channel, version: string) {
    if (!signatures.has(version)) {
      const file = join(dir, `${version}.exe`);
      copyFileSync(INSTALLER, file);
      signatures.set(version, sign(file, version));
    }
    heads[channel] = version;
  }
  serve("release", serves.release);
  serve("dev", serves.dev);

  const log = join(dir, "installed.txt");
  return {
    serve,
    downloads,
    /** Serves other bytes than the ones signed. */
    tamper: () => (installer.bytes = Buffer.concat([installer.bytes, Buffer.from("x")])),
    env: { GITGUD_UPDATE_ENDPOINT: `${url}/{channel}/latest.json`, GITGUD_E2E_INSTALLED: log },
    ranInstaller: () => existsSync(log),
    /** The arguments the installer was started with. */
    async installed() {
      const deadline = Date.now() + 10_000;
      while (!existsSync(log) || !readFileSync(log, "utf8")) {
        assert.ok(Date.now() < deadline, "the installer never ran");
        await new Promise((r) => setTimeout(r, 50));
      }
      return readFileSync(log, "utf8");
    },
  };
}

async function openUpdates(page: Page) {
  await page.getByRole("tab", { name: /Library/ }).waitFor({ timeout: 30_000 });
  await page.keyboard.press("Control+,");
  const section = page.locator("#sec-updates");
  await section.getByLabel("Release channel").waitFor();
  return section;
}

const offer = (page: Page, title: string) => page.getByRole("dialog", { name: title });

test("a dev build installs the next one, and gitgud ends so the installer can replace it", async (t) => {
  const served = await channels(t, { release: OLD_RELEASE, dev: NEXT_DEV });
  const app = await launchApp(served.env, DEV_EXE);
  t.after(() => app.close());
  const updates = await openUpdates(app.page);
  await updates.getByText(`Running ${RUNNING}`).waitFor();
  await updates.getByLabel("Release channel").getByText(OLD_RELEASE).waitFor();
  await updates.getByLabel("Dev channel").getByText(NEXT_DEV).waitFor();

  await updates.getByRole("button", { name: "Check now" }).click();
  const dialog = offer(app.page, `gitgud ${NEXT_DEV} available`);
  await dialog.getByText(`What ${NEXT_DEV} brings.`).waitFor();
  await dialog.getByRole("button", { name: "Install and restart" }).click();

  assert.equal(await served.installed(), INSTALLER_ARGS);
  assert.equal(await app.exited, 0);
  assert.deepEqual(served.downloads, [NEXT_DEV]);
});

test("choosing Release keeps a newer dev build, until it goes back or a release passes it", async (t) => {
  const served = await channels(t, { release: OLD_RELEASE, dev: NEXT_DEV });
  const app = await launchApp(served.env, DEV_EXE);
  t.after(() => app.close());
  const updates = await openUpdates(app.page);

  await updates.getByRole("button", { name: "Release", exact: true }).click();
  await updates.getByText("Installed version is newer than Release.").waitFor();
  await updates.getByText("gitgud is up to date.").waitFor();

  served.serve("release", NEW_RELEASE);
  await updates.getByRole("button", { name: "Check now" }).click();
  const newer = offer(app.page, `gitgud ${NEW_RELEASE} available`);
  await newer.getByRole("button", { name: /^Later/ }).click();
  await newer.waitFor({ state: "detached" });

  served.serve("release", OLD_RELEASE);
  await updates.getByRole("button", { name: `Downgrade to ${OLD_RELEASE}…` }).click();
  const back = offer(app.page, `Downgrade to ${OLD_RELEASE}?`);
  assert.deepEqual(served.downloads, [], "nothing is downloaded before it's confirmed");
  await back.getByRole("button", { name: `Install ${OLD_RELEASE} and restart` }).click();

  assert.equal(await served.installed(), INSTALLER_ARGS);
  assert.equal(await app.exited, 0);
  assert.deepEqual(served.downloads, [OLD_RELEASE]);
});

test("an installer that isn't the signed one never runs", async (t) => {
  const served = await channels(t, { release: OLD_RELEASE, dev: NEXT_DEV });
  served.tamper();
  const app = await launchApp(served.env, DEV_EXE);
  t.after(() => app.close());
  const updates = await openUpdates(app.page);

  await updates.getByRole("button", { name: "Check now" }).click();
  const dialog = offer(app.page, `gitgud ${NEXT_DEV} available`);
  const install = dialog.getByRole("button", { name: "Install and restart" });
  await install.click();

  await dialog.getByText(/cannot install the update: .*signature/i).waitFor();
  await install.waitFor();
  assert.deepEqual(served.downloads, [NEXT_DEV]);
  assert.ok(!served.ranInstaller());
});

test("a release build gets the newest dev build by choosing Dev; a portable copy gets its page", async (t) => {
  const served = await channels(t, { release: "0.1.0", dev: NEXT_DEV });
  const app = await launchApp(served.env);
  t.after(() => app.close());
  const updates = await openUpdates(app.page);

  await updates.getByRole("button", { name: "Check now" }).click();
  await updates.getByText("gitgud is up to date.").waitFor();
  await updates.getByRole("button", { name: "Dev", exact: true }).click();
  const dialog = offer(app.page, `gitgud ${NEXT_DEV} available`);
  await dialog.getByText("Portable copy: download the update from the release page.").waitFor();
  await dialog.getByRole("button", { name: "Download" }).waitFor();
});
