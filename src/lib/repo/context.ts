import { getContext, setContext } from "svelte";
import type { RepoActions } from "./actions.svelte";
import type { RepoCommands } from "./commands.svelte";
import type { RepoMenus } from "./menus";
import type { RepoNavigation } from "./navigation.svelte";
import type { RepoSession } from "./session.svelte";

/** A repo tab's parts, for the components inside it. */
export interface RepoTab {
  session: RepoSession;
  nav: RepoNavigation;
  actions: RepoActions;
  commands: RepoCommands;
  menus: RepoMenus;
}

const KEY = Symbol("repo-tab");

export function setRepoTab(tab: RepoTab) {
  setContext(KEY, tab);
}

/** Empty for a component shown outside a repo tab. */
export function getRepoTab(): Partial<RepoTab> {
  return getContext<RepoTab | undefined>(KEY) ?? {};
}
