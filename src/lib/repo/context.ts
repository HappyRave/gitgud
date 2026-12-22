import { getContext, setContext } from "svelte";
import type { LfsFollow } from "$lib/lfs/follow.svelte";
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import type { HistoryEdits } from "$lib/plan/edits.svelte";
import type { RepoActions } from "./actions.svelte";
import type { RepoCommands } from "./commands.svelte";
import type { RepoExtras } from "./extras.svelte";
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
  extras: RepoExtras;
  edits: HistoryEdits;
  conflicts: Conflicts;
  watch: OverlapWatch;
  follow: LfsFollow;
  getActive?: () => boolean;
}

const KEY = Symbol("repo-tab");

export function setRepoTab(tab: RepoTab) {
  setContext(KEY, tab);
}

/** Empty for a component shown outside a repo tab. */
export function getRepoTab(): Partial<RepoTab> {
  return getContext<RepoTab | undefined>(KEY) ?? {};
}

/** The tab, for a component that only lives inside one. Throws outside a repo tab. */
export function repoTab(): RepoTab {
  const tab = getContext<RepoTab | undefined>(KEY);
  if (!tab) {
    throw new Error("this view needs a repo tab around it");
  }
  return tab;
}

/** The context that puts `tab` around a component (tests). */
export const repoTabContext = (tab: RepoTab) => new Map<symbol, RepoTab>([[KEY, tab]]);
