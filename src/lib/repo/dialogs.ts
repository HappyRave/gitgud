import type { IgnoreScope, PullStrategy, ResetMode } from "$lib/api";

/** The one dialog a repo tab shows at a time. */
export type Ask =
  | { kind: "merge"; rev: string; label: string }
  | { kind: "rebase"; onto: string }
  | { kind: "pull"; ahead: number; behind: number; upstream: string }
  | { kind: "push"; initialForce: boolean }
  | {
      kind: "branch";
      mode: "create" | "rename" | "checkoutRemote";
      currentName?: string;
      at?: string | null;
      atLabel?: string | null;
      remoteBranch?: string | null;
      name?: string;
    }
  | { kind: "deleteBranch"; type: "remote" | "forceLocal"; branch: string; remote?: string | null }
  | { kind: "deleteRemoteTag"; remote: string; tag: string }
  | { kind: "forceUnlock"; path: string; owner: string }
  | { kind: "reset"; id: string; shortId: string; subject: string }
  | { kind: "sequencer"; op: "cherryPick" | "revert"; id: string; shortId: string; subject: string }
  | { kind: "stash"; paths?: string[] }
  | { kind: "ignore"; path: string }
  | { kind: "tag"; target: string | null; targetLabel: string | null }
  | { kind: "lfs" }
  | { kind: "openAssets"; label: string; run: () => void };

export type AskOf<K extends Ask["kind"]> = Extract<Ask, { kind: K }>;

export interface PushOptions {
  remote: string;
  branch: string;
  remoteBranch: string;
  setUpstream: boolean;
  forceWithLease: boolean;
  unlockPaths: string[];
}

/** What each dialog's confirm runs, after the dialog has closed. */
export interface DialogActions {
  merge: (ask: AskOf<"merge">) => void;
  rebase: (ask: AskOf<"rebase">) => void;
  pull: (ask: AskOf<"pull">, strategy: PullStrategy, remember: boolean) => void;
  push: (ask: AskOf<"push">, opts: PushOptions) => void;
  branch: (ask: AskOf<"branch">, name: string, checkout: boolean) => void;
  deleteBranch: (ask: AskOf<"deleteBranch">) => void;
  deleteRemoteTag: (ask: AskOf<"deleteRemoteTag">) => void;
  forceUnlock: (ask: AskOf<"forceUnlock">) => void;
  reset: (ask: AskOf<"reset">, mode: ResetMode) => void;
  sequencer: (ask: AskOf<"sequencer">) => void;
  stash: (ask: AskOf<"stash">, message: string | null, includeUntracked: boolean) => void;
  ignore: (ask: AskOf<"ignore">, scope: IgnoreScope) => void;
  tag: (ask: AskOf<"tag">, name: string, message: string | null) => void;
}
