import { compare, isDev, isVersion } from "./semver.ts";

export type Channel = "release" | "dev";

export interface Entry {
  version: string;
  channel: Channel;
  /** `YYYY-MM-DD`, null while unreleased. */
  date: string | null;
  /** The first plain paragraph: the update popup's text and the site's lists. */
  summary: string;
  /** Top-level list items, as written. */
  items: string[];
  /** The markdown after the front matter, images pointing at the repo. */
  body: string;
  /** Where a dev build was built (`built:` in its front matter). */
  built: "locally" | "actions" | null;
}

export const REPO = "HappyRave/gitgud";
const RAW = `https://raw.githubusercontent.com/${REPO}`;

/** Splits `---` front matter (`key: value` lines) from the markdown after it. */
export function frontMatter(text: string): { meta: Record<string, string>; body: string } {
  const src = text.replace(/^﻿/, "").replace(/\r\n/g, "\n");
  const m = /^---\n([\s\S]*?)\n---\n?/.exec(src);
  if (!m) {
    return { meta: {}, body: src.trim() };
  }
  const meta: Record<string, string> = {};
  for (const line of m[1].split("\n")) {
    const kv = /^(\w+):\s*(.*)$/.exec(line.trim());
    if (kv) {
      meta[kv[1]] = kv[2].trim();
    }
  }
  return { meta, body: src.slice(m[0].length).trim() };
}

export function withFrontMatter(meta: Record<string, string>, body: string): string {
  const lines = Object.entries(meta).map(([k, v]) => `${k}: ${v}`);
  return `---\n${lines.join("\n")}\n---\n\n${body.trim()}\n`;
}

function blocks(body: string): string[] {
  return body.split(/\n\s*\n/).map((b) => b.trim()).filter(Boolean);
}

export function summaryOf(body: string): string {
  const para = blocks(body).find((b) => !/^(#|[-*+] |\d+\. |!\[|<|>|\||```)/.test(b));
  return para?.replace(/\s*\n\s*/g, " ").trim() ?? "";
}

export function itemsOf(body: string): string[] {
  return body
    .split("\n")
    .map((l) => /^[-*+] (.+)$/.exec(l))
    .filter((m): m is RegExpExecArray => m !== null)
    .map((m) => m[1].trim());
}

/** Relative image paths (`media/0.10.0/x.png`) as absolute URLs at the release's tag. */
export function absoluteImages(body: string, ref: string): string {
  const url = (path: string) => `${RAW}/${ref}/docs/changelog/${path.replace(/^\.\//, "")}`;
  return body
    .replace(/(!\[[^\]]*\]\()(?!https?:|\/)([^)\s]+)/g, (_, pre: string, path: string) => pre + url(path))
    .replace(/(<img\b[^>]*\bsrc=")(?!https?:|\/)([^"]+)/g, (_, pre: string, path: string) => pre + url(path));
}

/** Image paths a body refers to, relative to `docs/changelog/`. */
export function imagePaths(body: string): string[] {
  const out = new Set<string>();
  for (const m of body.matchAll(/!\[[^\]]*\]\((?!https?:|\/)([^)\s]+)/g)) {
    out.add(m[1].replace(/^\.\//, ""));
  }
  for (const m of body.matchAll(/<img\b[^>]*\bsrc="(?!https?:|\/)([^"]+)"/g)) {
    out.add(m[1].replace(/^\.\//, ""));
  }
  return [...out];
}

/** One notes file. `version` comes from its file name. */
export function parseEntry(version: string, text: string): Entry {
  if (!isVersion(version)) {
    throw new Error(`changelog file name is not a version: ${version}`);
  }
  const channel: Channel = isDev(version) ? "dev" : "release";
  const { meta, body } = frontMatter(text);
  const date = meta.date && /^\d{4}-\d{2}-\d{2}$/.test(meta.date) ? meta.date : null;
  const ref = channel === "release" ? `v${version}` : "dev";
  const built = meta.built === "locally" || meta.built === "actions" ? meta.built : null;
  return { version, channel, date, summary: summaryOf(body), items: itemsOf(body), body: absoluteImages(body, ref), built };
}

/** Every entry from `[name, text]` pairs (`0.10.0.md`, `dev/0.10.1-dev.5.md`), newest first; `next.md` files are skipped. */
export function parseAll(files: readonly (readonly [string, string])[]): Entry[] {
  const entries: Entry[] = [];
  for (const [name, text] of files) {
    const base = name.replace(/\\/g, "/").split("/").pop()!.replace(/\.md$/, "");
    if (base === "next" || base.toLowerCase() === "readme") {
      continue;
    }
    entries.push(parseEntry(base, text));
  }
  return entries.sort((a, b) => compare(b.version, a.version));
}

/** Dev entries above `from` and up to `to`: what going from `to` back to release `from` takes away. */
export function devBetween(entries: readonly Entry[], from: string, to: string): Entry[] {
  return entries.filter((e) => e.channel === "dev" && compare(e.version, from) > 0 && compare(e.version, to) <= 0);
}
