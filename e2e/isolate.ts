import { join } from "node:path";

/** What stands in for the machine's git config; the Rust tests use it too. */
export const GITCONFIG = join(import.meta.dirname, "../crates/gitgud-git/testing.gitconfig");

// Every git a test or gitgud starts inherits these, so the machine's own git config, ignore
// file and saved git choice can't change a result.
Object.assign(process.env, {
  GIT_CONFIG_GLOBAL: GITCONFIG,
  GIT_CONFIG_NOSYSTEM: "1",
  XDG_CONFIG_HOME: join(import.meta.dirname, "no-config"),
});
