import {
  aiDraftCommitMessage,
  commit,
  fetchRemotes,
  lfsFollowScene,
  lfsLock,
  lfsPartialUpdate,
  lfsUnlock,
  opLogPrune,
  pull,
  push,
  redo,
  refreshLocks,
  restoreFiles,
  restoreTo,
  undo,
  unitySetupAndRemerge,
  writeCommitGraph,
  type CommitOptions,
  type Opened,
  type OpEntry,
  type PullStrategy,
  type Row,
  type SceneShare,
} from "$lib/api";
import { followedNotice } from "$lib/lfs/follow.svelte";
import type { RepoActionsDeps } from "../actions.svelte";
import type { PushOptions } from "../dialogs";
import { confirmable } from "./confirmable";

const PULLED_NOTICE = {
  upToDate: "Already up to date",
  fastForwarded: "Pulled (fast-forward) · Ctrl+Z undoes it",
  merged: "Pulled (merged) · Ctrl+Z undoes it",
  rebased: "Pulled (rebased) · Ctrl+Z undoes it",
  conflicts: "Pull stopped on conflicts",
} as const;

export function createSyncActions(
  deps: RepoActionsDeps,
  write: (run: (id: number) => Promise<Opened>, done: string | undefined, label: string) => Promise<boolean>,
) {
  let pullAfterCommit = $state(false);

  const unlock = (filePath: string, force: boolean) => {
    return deps.session.call(`Unlocking ${filePath}…`, async (id) => {
      await lfsUnlock(id, filePath, force);
      return `Unlocked ${filePath}`;
    });
  };

  const startPull = (strategy: PullStrategy, remember: boolean) => {
    const { session } = deps;
    return session.network("pull", async (id) => {
      const { opened: next, outcome, lfs: followed } = await pull(id, strategy, remember);
      if (!session.current(id)) {
        return null;
      }
      if (outcome.kind === "upToDate" || outcome.kind === "diverged") {
        await session.presentRefs(next);
      } else {
        session.progress(id, "pull", {
          phase: "Refreshing working copy",
          percent: 0,
          done: 0,
          total: 0,
          bytes: null,
          cancellable: false,
        });
        await session.present(next);
      }
      if (outcome.kind === "diverged") {
        deps.nav.ask = { kind: "pull", ahead: outcome.ahead, behind: outcome.behind, upstream: outcome.upstream };
        return null;
      }
      const lfsLine = followed ? followedNotice(followed) : null;
      return lfsLine ? `${PULLED_NOTICE[outcome.kind]} · ${lfsLine}` : PULLED_NOTICE[outcome.kind];
    });
  };

  const restoreFilesNow = (entry: OpEntry) => {
    void write((id) => restoreFiles(id, entry.id), undefined, "Restoring files…");
  };

  return {
    get pullAfterCommit() {
      return pullAfterCommit;
    },
    set pullAfterCommit(v: boolean) {
      pullAfterCommit = v;
    },
    unlock,
    refreshLocks: () => {
      const { session } = deps;
      if (session.id !== null) {
        refreshLocks(session.id).catch(session.reportError);
      }
    },
    lockFile: (filePath: string) => {
      return deps.session.call(`Locking ${filePath}…`, async (id) => {
        await lfsLock(id, filePath);
        return `Locked ${filePath}`;
      });
    },
    /** Unlocks a file of yours; `force` on someone else's asks first, naming them. */
    unlockFile: (filePath: string, force = false) => {
      if (force) {
        const owner = deps.extras.locks.find((l) => l.path === filePath)?.owner ?? "Someone";
        deps.nav.ask = { kind: "forceUnlock", path: filePath, owner };
        return;
      }
      void unlock(filePath, false);
    },
    setupAndRemergeUnity: () => {
      const { session, extras } = deps;
      return session.task("Re-merging Unity files…", async (id) => {
        const { opened, unity } = await unitySetupAndRemerge(id);
        extras.unityState = unity;
        await session.present(opened);
        return "Configured Smart Merge and re-merged Unity files";
      });
    },
    revert: (kind: "undo" | "redo") => {
      const { session, edits } = deps;
      return session.task(kind === "undo" ? "Undoing…" : "Redoing…", async (id) => {
        if (kind === "undo" && session.undoDrift) {
          return `Nothing undone. ${session.undoDrift.reason}`;
        }
        const result = kind === "undo" ? await undo(id) : await redo(id);
        edits.done = null;
        if (kind === "undo") {
          session.proposed.undo(id, (m) => (result.proposalId ? m.proposal === result.proposalId : m.action === result.action));
        } else {
          session.proposed.redo(result.action, result.proposalId);
        }
        await session.present(result.opened);
        return `${kind === "undo" ? "Undid" : "Redid"}: ${result.action}`;
      });
    },
    startFetch: (prune = false) => {
      const { session } = deps;
      return session.network("fetch", async (id) => {
        const next = await fetchRemotes(id, prune);
        if (!session.current(id)) {
          return null;
        }
        await session.presentRefs(next);
        return "Fetched";
      });
    },
    startPull,
    pullAuto: () => {
      void startPull("auto", false);
    },
    startPush: (opts: PushOptions) => {
      const { session } = deps;
      return session.network("push", async (id) => {
        const { opened: next, stillLocked } = await push(
          id,
          opts.remote,
          opts.branch,
          opts.remoteBranch,
          opts.setUpstream,
          opts.lease,
          opts.unlockPaths,
        );
        if (!session.current(id)) {
          return null;
        }
        const { edits } = deps;
        if (edits.done?.branch === opts.branch) {
          edits.done = { ...edits.done, pushed: null };
        }
        await session.presentRefs(next);
        if (stillLocked.length > 0) {
          session.reportError(`Pushed, but failed to unlock LFS ${stillLocked.length === 1 ? "file" : "files"}: ${stillLocked.join(", ")}`);
        }
        const verb = opts.lease !== null ? "Force-pushed" : "Pushed";
        return `${verb} ${opts.branch} to ${opts.remote}/${opts.remoteBranch}`;
      });
    },
    restoreToEntry: (entry: OpEntry) => {
      const { session } = deps;
      return session.task("Restoring…", async (id) => {
        const result = await restoreTo(id, entry.id);
        session.proposed.undo(id, (m) => m.time >= entry.time);
        await session.present(result.opened);
        return `Restored to before: ${result.action}`;
      });
    },
    restoreFilesNow,
    /** Puts the entry's files back; asks first when its commits would stay behind them. */
    restoreEntryFiles: (entry: OpEntry) => {
      if (entry.movedHead) {
        deps.nav.ask = { kind: "restoreFiles", entry };
        return;
      }
      restoreFilesNow(entry);
    },
    pruneOpLog: () => {
      const { session, extras } = deps;
      return session.call("Pruning op log…", async (id) => {
        extras.opStats = await opLogPrune(id);
        extras.opLogBump++;
        return "Pruned old op-log entries";
      });
    },
    optimizeCommitGraph: () => {
      return deps.session.call("Writing commit-graph cache…", async (id) => {
        await writeCommitGraph(id);
        return "Commit-graph cache updated";
      });
    },
    draftCommitMessage: async (): Promise<string | null> => {
      const { session } = deps;
      if (!session.opened) {
        return null;
      }
      let drafted: string | null = null;
      await session.call("Drafting commit message…", async (id) => {
        drafted = await aiDraftCommitMessage(id);
      });
      return drafted;
    },
    commitThenPull: () => {
      pullAfterCommit = true;
      deps.watch.dismiss();
      deps.nav.goToCommit();
    },
    /** Downloads what the followed scenes miss, whatever its size. */
    downloadForScenes: () => {
      const { session, follow } = deps;
      return session.network("lfs", async (id) => {
        const followed = await lfsPartialUpdate(id, null, null);
        if (!session.current(id)) {
          return null;
        }
        follow.dismissWaiting();
        return followedNotice(followed) ?? "LFS files are up to date";
      });
    },
    followScene: (scene: SceneShare) => {
      const { session, follow } = deps;
      follow.dismissOffer();
      return session.network("lfs", async (id) => {
        const followed = await lfsFollowScene(id, scene.path);
        return session.current(id) ? (followedNotice(followed) ?? `Following ${scene.path}`) : null;
      });
    },
    copyHash: (row: Row) => {
      const { session } = deps;
      navigator.clipboard.writeText(row.id).then(
        () => {
          session.notice = `Copied ${row.shortId}`;
        },
        (err) => session.reportError(`Couldn't copy the hash: ${err}`),
      );
    },
    /** Rejects with why it failed. */
    commit: async (message: string, options?: CommitOptions) => {
      const label = options?.amend ? "Amending…" : "Committing…";
      const refused = await confirmable(deps.session, (id) => commit(id, message, options), undefined, label);
      if (refused) {
        throw refused;
      }
      deps.session.proposed.clear();
      if (pullAfterCommit) {
        pullAfterCommit = false;
        void startPull("auto", false);
      }
    },
  };
}
