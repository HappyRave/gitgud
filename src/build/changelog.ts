import { join } from "node:path";
import { marked } from "marked";
import type { Plugin } from "vite";
import type { Entry } from "../../scripts/release/changelog.ts";
import { readChangelog } from "../../scripts/release/changelogFiles.ts";

const ID = "virtual:changelog";
const RESOLVED = `\0${ID}`;

export type Note = Omit<Entry, "body"> & { html: string };

export function render(entries: readonly Entry[]): Note[] {
  return entries.map(({ body, ...rest }) => ({ ...rest, html: marked.parse(body, { async: false }) }));
}

/** `virtual:changelog`: every notes file under `docs/changelog`, rendered, newest first. */
export function changelog(root: string): Plugin {
  const dir = join(root, "docs", "changelog");
  return {
    name: "gitgud-changelog",
    resolveId: (id) => (id === ID ? RESOLVED : undefined),
    load(id) {
      if (id !== RESOLVED) {
        return undefined;
      }
      return `export default ${JSON.stringify(render(readChangelog(dir)))};`;
    },
    handleHotUpdate({ file, server }) {
      if (file.replace(/\\/g, "/").includes("/docs/changelog/")) {
        const mod = server.moduleGraph.getModuleById(RESOLVED);
        if (mod) {
          server.moduleGraph.invalidateModule(mod);
        }
        server.ws.send({ type: "full-reload" });
      }
    },
  };
}
