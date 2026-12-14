import type { Entry } from "./changelog.ts";

export interface Asset {
  name: string;
  bytes: number;
  sha256: string;
  about: string;
}

export const DEV_POPUP_ITEMS = 6;

/** What the in-app update popup shows (`latest.json`'s notes). */
export function popupNotes(entry: Entry): string {
  if (entry.channel === "release") {
    return entry.summary;
  }
  const shown = entry.items.slice(0, DEV_POPUP_ITEMS).map((i) => `- ${i}`);
  const more = entry.items.length - shown.length;
  return [entry.summary, ...shown, ...(more > 0 ? [`- and ${more} more`] : [])].filter(Boolean).join("\n");
}

function downloads(assets: readonly Asset[], version: string): string {
  const rows = assets.map(
    (a) => `| \`${a.name}\` | ${a.bytes.toLocaleString("en-US")} B | ${a.about} | \`${a.sha256}\` |`,
  );
  return [
    "## Downloads (Windows x64)",
    "",
    "| Package | Size | Contents & Notes | SHA-256 |",
    "| --- | ---: | --- | --- |",
    ...rows,
    "",
    `\`latest.json\` and \`gitgud_${version}_x64-setup.exe.sig\` are the in-app updater's manifest and signature.`,
  ].join("\n");
}

export type BuiltBy = "actions" | "locally";

/** The GitHub release's body. */
export function releaseBody(entry: Entry, assets: readonly Asset[], builtBy: BuiltBy): string {
  const title = entry.channel === "dev" ? `# gitgud ${entry.version} (dev build)` : `# gitgud ${entry.version}`;
  const verification =
    builtBy === "actions"
      ? "Built by GitHub Actions after `cargo fmt` / `clippy -D warnings` / `cargo nextest run --workspace`, `svelte-check` and `vitest run` passed."
      : "Built locally after `cargo fmt` / `clippy -D warnings` / `cargo test --workspace`, `svelte-check` and `vitest run` passed.";
  const lead =
    entry.channel === "dev"
      ? "A test build on the Dev channel: Settings › Updates › Dev. Going back to Release never loses work."
      : "";
  return [
    title,
    lead,
    entry.body,
    downloads(assets, entry.version),
    "## Verification",
    verification,
    "The executables are not Authenticode-signed (Windows SmartScreen prompt expected on first launch).",
  ]
    .filter(Boolean)
    .join("\n\n");
}
