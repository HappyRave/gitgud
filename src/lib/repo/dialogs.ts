import type { IgnoreScope, OpEntry, PullStrategy, ResetMode, Reversion } from "$lib/api";

/** What the Reset dialog can do: a reset, or a plain move forward when the target is ahead. */
export type ResetChoice = ResetMode | "fastForward";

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
  | { kind: "restoreFiles"; entry: OpEntry }
  | { kind: "sequencer"; op: "cherryPick" | "revert"; id: string; shortId: string; subject: string }
  | { kind: "stash"; paths?: string[] }
  | { kind: "ignore"; path: string }
  | { kind: "tag"; target: string | null; targetLabel: string | null }
  | { kind: "lfs" }
  | { kind: "undoCommits"; reversions: Reversion[]; run: () => void }
  | { kind: "openAssets"; label: string; run: () => void };

export type AskOf<K extends Ask["kind"]> = Extract<Ask, { kind: K }>;

export interface PushOptions {
  remote: string;
  branch: string;
  remoteBranch: string;
  setUpstream: boolean;
  /** Force-push over this commit id only (empty: no such branch yet); null pushes without force. */
  lease: string | null;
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
  reset: (ask: AskOf<"reset">, mode: ResetChoice) => void;
  restoreFiles: (ask: AskOf<"restoreFiles">) => void;
  sequencer: (ask: AskOf<"sequencer">) => void;
  stash: (ask: AskOf<"stash">, message: string | null, includeUntracked: boolean) => void;
  ignore: (ask: AskOf<"ignore">, scope: IgnoreScope) => void;
  tag: (ask: AskOf<"tag">, name: string, message: string | null) => void;
}
