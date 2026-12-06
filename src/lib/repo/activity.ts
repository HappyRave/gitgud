import { getContext, setContext } from "svelte";

export interface RepoProgressContext {
  activity: <T>(label: string, run: () => Promise<T>) => Promise<T>;
  runLfs?: <T>(run: (id: number) => Promise<{ value: T; notice: string | null }>) => Promise<T>;
}

const KEY = Symbol("repo-progress");
const FALLBACK: RepoProgressContext = {
  activity: (_label, run) => run(),
};

export function setRepoProgress(ctx: RepoProgressContext) {
  setContext(KEY, ctx);
}

export function getRepoProgress(): RepoProgressContext {
  return getContext<RepoProgressContext | undefined>(KEY) ?? FALLBACK;
}
