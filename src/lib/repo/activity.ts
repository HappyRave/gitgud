import { getContext, setContext } from "svelte";

export interface RepoProgressContext {
  activity: <T>(label: string, run: () => Promise<T>) => Promise<T>;
  /** Runs an LFS download shown on the tab, which can cancel it. */
  runLfs: <T>(run: () => Promise<T>) => Promise<T>;
}

const KEY = Symbol("repo-progress");
const FALLBACK: RepoProgressContext = {
  activity: (_label, run) => run(),
  runLfs: (run) => run(),
};

export function setRepoProgress(ctx: RepoProgressContext) {
  setContext(KEY, ctx);
}

export function getRepoProgress(): RepoProgressContext {
  return getContext<RepoProgressContext | undefined>(KEY) ?? FALLBACK;
}
