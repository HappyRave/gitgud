import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { out, PNPM, pnpm, ROOT, step } from "../scripts/release/sh.ts";

const DIR = join(ROOT, "target", "e2e-updater");
const KEY = join(DIR, "test.key");
const APP = join(DIR, "app");

/** The version of the dev build the updater test runs. */
export const RUNNING = "9.0.0-dev.2";
/** That build, as if installed (an uninstaller beside it), trusting the test's own key. */
export const DEV_EXE = join(APP, "gitgud.exe");
/** Stands in for the real installer: it only writes down how it was started. */
export const INSTALLER = join(DIR, "installer.exe");

/** Signs `file` as the installer of `version` with the test's key. */
export function sign(file: string, version: string): string {
  // An empty password argument gets lost on the way through pnpm's .cmd shim.
  const env = { TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" };
  out(PNPM[0], [...PNPM[1], "exec", "tauri", "signer", "sign", "-f", KEY, "--app-version", version, file], env);
  return readFileSync(`${file}.sig`, "utf8").trim();
}

function main() {
  mkdirSync(APP, { recursive: true });
  if (!existsSync(KEY)) {
    pnpm("updater test key", ["exec", "tauri", "signer", "generate", "--ci", "-w", KEY]);
  }
  step("updater test installer", "rustc", ["-o", INSTALLER, join(import.meta.dirname, "installer.rs")]);

  const reuseFrontend = process.argv.includes("--reuse-frontend") && existsSync(join(ROOT, "build", "index.html"));
  if (!reuseFrontend) {
    pnpm("dev build's frontend", ["build"], { GITGUD_VERSION: RUNNING });
  }
  const config = join(DIR, "tauri.conf.json");
  writeFileSync(
    config,
    JSON.stringify({
      version: RUNNING,
      build: { beforeBuildCommand: "" },
      plugins: { updater: { pubkey: readFileSync(`${KEY}.pub`, "utf8").trim() } },
    }),
  );
  pnpm("dev build", ["exec", "tauri", "build", "--debug", "--no-bundle", "--config", config]);
  copyFileSync(join(ROOT, "target", "debug", "gitgud.exe"), DEV_EXE);
  writeFileSync(join(APP, "uninstall.exe"), "");
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main();
}
