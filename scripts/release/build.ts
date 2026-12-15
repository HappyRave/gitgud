import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "./semver.ts";
import { args, fail, fileVersion, pnpm, powershell, ROOT } from "./sh.ts";

export const NSIS = join(ROOT, "target", "release", "bundle", "nsis");
export const PORTABLE = join(ROOT, "target", "release", "bundle", "portable");

export const setupName = (version: string) => `gitgud_${version}_x64-setup.exe`;

/** The files a build of `version` leaves, as published. */
export function builtFiles(version: string) {
  return {
    setup: join(NSIS, setupName(version)),
    sig: join(NSIS, `${setupName(version)}.sig`),
    zip: join(PORTABLE, `gitgud_${version}_x64-portable.zip`),
    exe: join(PORTABLE, `gitgud_${version}_x64.exe`),
  };
}

/**
 * Builds the installer (signed for the updater) and the portable files for `version`. The version is
 * handed to Tauri as config and to cargo / vite as `GITGUD_VERSION`; the version files are not touched.
 */
/** The updater signing key for Tauri, from the environment or `%USERPROFILE%\\.tauri\\gitgud.key`; fails without one. */
export function signingEnv(): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = { TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "" };
  if (!process.env.TAURI_SIGNING_PRIVATE_KEY) {
    const key = join(process.env.USERPROFILE ?? "", ".tauri", "gitgud.key");
    if (!existsSync(key)) {
      fail(`no updater signing key: set TAURI_SIGNING_PRIVATE_KEY or put the key at ${key}`);
    }
    env.TAURI_SIGNING_PRIVATE_KEY = readFileSync(key, "utf8").trim();
  }
  return env;
}

export function build(version: string) {
  parse(version);
  const env: NodeJS.ProcessEnv = { GITGUD_VERSION: version, ...signingEnv() };
  const versionConf = join(ROOT, "target", "gitgud-version.conf.json");
  mkdirSync(join(ROOT, "target"), { recursive: true });
  writeFileSync(versionConf, JSON.stringify({ version }));
  powershell("bundled git + CLI", "prepare-bundle.ps1", [], env);
  pnpm(
    "installer",
    ["exec", "tauri", "build", "--bundles", "nsis", "--config", "src-tauri/tauri.bundle.conf.json", "--config", versionConf],
    env,
  );
  powershell("portable", "package-portable.ps1", ["-SkipBuild", "-Version", version], env);
  for (const f of Object.values(builtFiles(version))) {
    if (!existsSync(f)) {
      fail(`the build left no ${f}`);
    }
  }
}

if (resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  build(args().values.get("version") ?? fileVersion());
}
