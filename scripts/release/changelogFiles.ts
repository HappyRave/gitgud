import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { type Entry, parseAll } from "./changelog.ts";

/** `[name, text]` for every notes file under `dir` (`docs/changelog`) and its `dev/`. */
export function changelogFiles(dir: string): [string, string][] {
  const read = (sub: string) => {
    const d = join(dir, sub);
    if (!existsSync(d)) {
      return [];
    }
    return readdirSync(d)
      .filter((n) => n.endsWith(".md"))
      .map((n): [string, string] => [sub ? `${sub}/${n}` : n, readFileSync(join(d, n), "utf8")]);
  };
  return [...read(""), ...read("dev")];
}

export function readChangelog(dir: string): Entry[] {
  return parseAll(changelogFiles(dir));
}
