import assert from "node:assert/strict";
import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const ROOT = join(import.meta.dirname, "..");
const HOOKS = join(ROOT, "src-tauri", "windows", "hooks.nsh");
const CLI_BIN = join(ROOT, "target", "debug", "gitgud-cli.exe");
const CLI = "gitgud-cli.exe";

// Tauri's own copy, there once a bundle was built, or an installed one.
const MAKENSIS = [
  join(process.env.LOCALAPPDATA ?? "", "tauri", "NSIS", "makensis.exe"),
  join(process.env["ProgramFiles(x86)"] ?? "", "NSIS", "makensis.exe"),
].find((p) => existsSync(p));

// The hooks where Tauri's template puts them. The post hooks stay out: they edit the user's PATH.
const script = (cli: string, setup: string) => `
Unicode true
RequestExecutionLevel user
SilentInstall silent
SilentUnInstall silent
Name "gitgud hooks test"
OutFile "${setup}"
!include "${HOOKS}"
Section Install
  SetOutPath $INSTDIR
  !ifmacrodef NSIS_HOOK_PREINSTALL
    !insertmacro NSIS_HOOK_PREINSTALL
  !endif
  File /a "/oname=${CLI}" "${cli}"
  WriteUninstaller "$INSTDIR\\uninstall.exe"
SectionEnd
Section Uninstall
  !ifmacrodef NSIS_HOOK_PREUNINSTALL
    !insertmacro NSIS_HOOK_PREUNINSTALL
  !endif
  Delete "$INSTDIR\\${CLI}"
SectionEnd
`;

async function stop(child: ChildProcess) {
  if (child.exitCode === null && child.signalCode === null) {
    const exited = once(child, "exit");
    child.kill();
    await exited;
  }
}

test("an update replaces gitgud-cli while agents run it", { skip: MAKENSIS || process.env.CI ? false : "no makensis" }, async (t) => {
  assert.ok(MAKENSIS, "makensis not found on CI");
  assert.ok(existsSync(CLI_BIN), "no debug gitgud-cli: `pnpm e2e` builds it");
  const dir = mkdtempSync(join(tmpdir(), "gitgud-installer-"));
  const agents: ChildProcess[] = [];
  t.after(async () => {
    await Promise.all(agents.map(stop));
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });
  const installed = join(dir, "app");
  mkdirSync(installed);

  const cliOf = (version: string) => join(dir, `cli-${version}.exe`);
  const at = (version: string) => readFileSync(join(installed, CLI)).equals(readFileSync(cliOf(version)));
  const setUp = (version: string) => {
    const cli = cliOf(version);
    const setup = join(dir, `setup-${version}.exe`);
    const nsi = join(dir, `${version}.nsi`);
    copyFileSync(CLI_BIN, cli);
    appendFileSync(cli, version);
    writeFileSync(nsi, script(cli, setup));
    execFileSync(MAKENSIS!, ["-V2", nsi], { encoding: "utf8" });
    return spawnSync(setup, ["/S", `/D=${installed}`], { timeout: 30_000 });
  };
  const install = (version: string) => {
    setUp(version);
    assert.ok(at(version), `gitgud-cli is not at ${version}`);
  };
  const startAgent = async () => {
    const child = spawn(join(installed, CLI), ["mcp", "--repo", ROOT], { stdio: ["pipe", "ignore", "inherit"] });
    agents.push(child);
    await once(child, "spawn");
  };
  const files = () => readdirSync(installed).sort();

  install("v1");
  await startAgent();
  install("v2");
  await startAgent();
  install("v3");
  assert.ok(agents.every((a) => a.exitCode === null && a.signalCode === null), "an update stopped an agent's gitgud-cli");
  assert.equal(files().length, 4, `two old copies stay while they run: ${files()}`);

  await stop(agents[0]);
  install("v4");
  assert.equal(files().length, 3, `the copy no longer running goes: ${files()}`);

  await stop(agents[1]);
  // Held so that it can't even be renamed, as a virus scan does.
  const hold = `$f = [IO.File]::Open('${join(installed, CLI)}', 'Open', 'Read', 'Read'); 'held'; [Console]::ReadLine()`;
  const holder = spawn("powershell.exe", ["-NoProfile", "-Command", hold], { stdio: ["pipe", "pipe", "inherit"] });
  agents.push(holder);
  await once(holder.stdout, "data");
  const refused = setUp("v5");
  assert.equal(refused.error, undefined, "a silent update waits for an answer nobody can give");
  assert.ok(refused.status !== 0 && at("v4"), "an update that can't replace gitgud-cli stops and says it failed");
  await stop(holder);
  // `_?=` keeps the uninstaller in this process, so it can be waited for; it can't delete itself then.
  spawnSync(join(installed, "uninstall.exe"), ["/S", `_?=${installed}`], { timeout: 30_000, windowsVerbatimArguments: true });
  assert.deepEqual(files(), ["uninstall.exe"]);
});
