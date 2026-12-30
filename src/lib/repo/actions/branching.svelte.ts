import {
  checkout,
  checkoutOption,
  checkoutOptions,
  checkoutRemote,
  cherryPick,
  createBranch,
  deleteBranch,
  deleteRemoteBranch,
  deleteRemoteTag,
  deleteTag,
  fastForward,
  merge,
  openExternalUrl,
  prUrl,
  pushTag,
  rebase,
  renameBranch,
  restack,
  revertCommit,
  setUpstream,
  stashAndCheckout,
  stashApply,
  stashDrop,
  stashPop,
  unityCheckOpenAssets,
  type CheckoutOption,
  type Opened,
  type Row,
} from "$lib/api";
import type { Failure } from "$lib/failure";
import { checkoutLabel, checkoutTarget } from "$lib/graph/checkout";
import { fileName, plural } from "$lib/text";
import type { RepoActionsDeps } from "../actions.svelte";
import type { StashRef } from "../detail";
import type { AskOf } from "../dialogs";

export function createBranchingActions(
  deps: RepoActionsDeps,
  write: (run: (id: number) => Promise<Opened>, done: string | undefined, label: string) => Promise<boolean>,
) {
  let guardSeq = 0;
  let checkoutSeq = 0;
  /** The switch git refused over uncommitted edits, until another error or action replaces its banner. */
  let held = $state.raw<{ option: CheckoutOption; error: Failure } | null>(null);

  const heldSwitch = $derived.by(() => {
    const current = held;
    if (!current || current.error !== deps.session.error || current.error.files.length === 0) {
      return null;
    }
    const { files, kind } = current.error;
    const first = fileName(files[0]);
    const rest = files.length > 1 ? ` and ${plural(files.length - 1, "other file")}` : "";
    return {
      title: `Can't switch to ${checkoutTarget(current.option).name}`,
      text:
        kind !== "newFilesInTheWay"
          ? `Uncommitted changes to ${first}${rest} would be overwritten`
          : files.length > 1
            ? `Untracked ${first}${rest} exist in the target branch and would be overwritten`
            : `Untracked file ${first} exists in the target branch and would be overwritten`,
      actions: [
        {
          label: "Commit first",
          run: () => {
            deps.session.error = null;
            deps.nav.goToCommit();
          },
        },
        { label: "Stash and switch", primary: true, run: () => stashAndSwitch(current.option) },
      ],
    };
  });

  async function guardAssets(label: string, range: string, run: () => void) {
    const { session } = deps;
    const opened = session.opened;
    // Always asked: Unity may have started since the Unity state was last read.
    if (!opened) {
      run();
      return;
    }
    const id = opened.id;
    const mine = ++guardSeq;
    try {
      const touches = await session.activity("Checking open Unity assets…", () => unityCheckOpenAssets(id, range));
      if (mine !== guardSeq || !session.current(id)) {
        return;
      }
      if (touches) {
        deps.nav.ask = { kind: "openAssets", label, run };
        return;
      }
    } catch (err) {
      if (mine !== guardSeq || !session.current(id)) {
        return;
      }
      console.error("check open Unity assets:", err);
    }
    run();
  }

  function switchTo(option: CheckoutOption, run: (id: number) => Promise<Opened>, done?: string) {
    const { name, rev } = checkoutTarget(option);
    void guardAssets(`Check out ${name}`, `HEAD..${rev}`, async () => {
      const ok = await write(run, done, `Checking out ${name}…`);
      const error = deps.session.error;
      held = !ok && error ? { option, error } : null;
    });
  }

  function stashAndSwitch(option: CheckoutOption) {
    const { name } = checkoutTarget(option);
    void write((id) => stashAndCheckout(id, option), `Changes stashed, switched to ${name} · Ctrl+Z to undo both`, `Checking out ${name}…`);
  }

  function runCheckout(option: CheckoutOption) {
    if (option.kind === "track" && option.taken) {
      deps.nav.ask = { kind: "branch", mode: "checkoutRemote", remoteBranch: option.remote };
      return;
    }
    switchTo(option, (id) => checkoutOption(id, option), `Checked out ${checkoutTarget(option).name} · Ctrl+Z to undo`);
  }

  const stashWrite = (kind: "apply" | "pop" | "drop", { id: stash, index }: StashRef) => {
    const run = { apply: stashApply, pop: stashPop, drop: stashDrop }[kind];
    const [doing, done] = { apply: ["Applying", "Applied"], pop: ["Popping", "Popped"], drop: ["Dropping", "Dropped"] }[kind];
    return write((id) => run(id, stash), `${done} stash@{${index}} · Ctrl+Z to undo`, `${doing} stash@{${index}}…`);
  };

  return {
    get heldSwitch() {
      return heldSwitch;
    },
    guardedCheckout: (branch: string) => {
      switchTo({ kind: "switch", branch }, (id) => checkout(id, branch));
    },
    /** Moves the current branch forward to `commit`, files included. */
    fastForwardTo: (commit: string, shortId: string) => {
      const label = `Fast-forward to ${shortId}`;
      void guardAssets(label, `HEAD..${commit}`, () =>
        void write((id) => fastForward(id, commit), `Fast-forwarded to ${shortId} · Ctrl+Z to undo`, `Fast-forwarding to ${shortId}…`),
      );
    },
    /** Switches to `local`, created to track `remote` (`origin/x`); asks for a name when there is a branch called so. */
    checkoutRemoteBranch: (remote: string, local: string) => {
      runCheckout({ kind: "track", remote, local, taken: !!deps.extras.localBranch(local) });
    },
    checkoutRow: async (row: Row, x: number, y: number) => {
      const { session, conflicts, nav } = deps;
      if (!session.opened || session.busy || conflicts.view) {
        return;
      }
      const id = session.opened.id;
      const mine = ++checkoutSeq;
      let options: CheckoutOption[];
      try {
        options = await session.activity("Loading checkout options…", () => checkoutOptions(id, row.id));
      } catch (err) {
        if (mine === checkoutSeq && session.current(id)) {
          session.reportError(err);
        }
        return;
      }
      if (mine !== checkoutSeq || !session.current(id) || session.busy || conflicts.view) {
        return;
      }
      if (options.length === 1) {
        runCheckout(options[0]);
      } else if (options.length > 1) {
        nav.checkoutMenu = { x, y, items: options.map((o) => ({ label: checkoutLabel(o), run: () => runCheckout(o) })) };
      }
    },
    stashWrite,
    stashApply: (stash: StashRef) => stashWrite("apply", stash),
    stashPop: (stash: StashRef) => stashWrite("pop", stash),
    stashDrop: (stash: StashRef) => stashWrite("drop", stash),
    startMerge: async (rev: string, label: string) => {
      const { session } = deps;
      const into = session.branchName;
      void guardAssets(`Merge ${label} into ${into}`, `HEAD...${rev}`, async () => {
        if ((await write((id) => merge(id, rev), undefined, `Merging ${label} into ${into}…`)) && !session.merging) {
          session.notice = `Merged ${label} into ${into}`;
        }
      });
    },
    setBranchUpstream: (branch: string, upstream: string | null) => {
      void write(
        (id) => setUpstream(id, branch, upstream),
        upstream ? `Tracking ${upstream}` : `Cleared upstream for ${branch}`,
        "Setting upstream…",
      );
    },
    startRebase: async (onto: string) => {
      const { session } = deps;
      const branch = session.branchName;
      void guardAssets(`Rebase ${branch} onto ${onto}`, `${onto}...HEAD`, async () => {
        if ((await write((id) => rebase(id, onto), undefined, `Rebasing ${branch} onto ${onto}…`)) && !session.rebasing) {
          session.notice = `Rebased ${branch} onto ${onto} · Ctrl+Z to undo`;
        }
      });
    },
    submitBranch: (a: AskOf<"branch">, name: string, checkoutNew: boolean) => {
      if (a.mode === "create") {
        void write((id) => createBranch(id, name, a.at ?? null, checkoutNew), `Created ${name} · Ctrl+Z to undo`, `Creating ${name}…`);
      } else if (a.mode === "rename" && a.currentName) {
        const from = a.currentName;
        void write((id) => renameBranch(id, from, name), `Renamed ${from} to ${name} · Ctrl+Z to undo`, `Renaming ${from}…`);
      } else if (a.mode === "checkoutRemote" && a.remoteBranch) {
        const remoteBranch = a.remoteBranch;
        switchTo(
          { kind: "track", remote: remoteBranch, local: name, taken: false },
          (id) => checkoutRemote(id, remoteBranch, name),
          `Checked out ${name} · Ctrl+Z to undo`,
        );
      }
    },
    deleteTag: (name: string) => write((id) => deleteTag(id, name), `Deleted tag ${name}`, `Deleting tag ${name}…`),
    pushTag: (remote: string, name: string) => {
      return deps.session.network("push", async (id) => {
        await pushTag(id, remote, name);
        return `Pushed tag ${name} to ${remote}`;
      });
    },
    confirmDeleteRemoteTag: ({ remote, tag: name }: AskOf<"deleteRemoteTag">) => {
      return deps.session.network(
        "push",
        async (id) => {
          await deleteRemoteTag(id, remote, name);
          return `Deleted tag ${name} on ${remote}`;
        },
        "Delete",
      );
    },
    runRestack: (topBranch: string, onto: string) => {
      return write(
        (id) => restack(id, topBranch, onto),
        `Restacked ${topBranch} onto ${onto} · Ctrl+Z to undo`,
        `Restacking ${topBranch} onto ${onto}…`,
      );
    },
    openStackPr: (url: string) => {
      openExternalUrl(url).catch(deps.session.reportError);
    },
    deleteBranch: async (branch: string, remote?: string) => {
      const { session } = deps;
      if (remote) {
        deps.nav.ask = { kind: "deleteBranch", type: "remote", branch, remote };
        return;
      }
      const ok = await write((id) => deleteBranch(id, branch, false), `Deleted ${branch} · Ctrl+Z to undo`, `Deleting ${branch}…`);
      if (!ok && session.error?.kind === "notFullyMerged") {
        session.error = null;
        deps.nav.ask = { kind: "deleteBranch", type: "forceLocal", branch };
      }
    },
    confirmDeleteBranch: (a: AskOf<"deleteBranch">) => {
      if (a.type === "remote" && a.remote) {
        const remote = a.remote;
        const { session } = deps;
        void session.network(
          "push",
          async (id) => {
            const next = await deleteRemoteBranch(id, remote, a.branch);
            if (!session.current(id)) {
              return null;
            }
            await session.presentRefs(next);
            return `Deleted ${remote}/${a.branch}`;
          },
          "Delete",
        );
      } else {
        void write((id) => deleteBranch(id, a.branch, true), `Deleted ${a.branch} · Ctrl+Z to undo`, `Deleting ${a.branch}…`);
      }
    },
    runSequencer: async (a: AskOf<"sequencer">) => {
      const { session } = deps;
      const pick = a.op === "cherryPick";
      const ok = await write(
        (id) => (pick ? cherryPick(id, a.id) : revertCommit(id, a.id)),
        undefined,
        `${pick ? "Cherry-picking" : "Reverting"} ${a.shortId}…`,
      );
      if (ok && !session.sequencer) {
        session.notice = `${pick ? "Cherry-picked" : "Reverted"} ${a.shortId} · Ctrl+Z to undo`;
      }
    },
    openPrForBranch: async (branch: string) => {
      const { session } = deps;
      if (!session.opened) {
        return;
      }
      try {
        const url = await prUrl(session.opened.id, branch);
        if (url) {
          await openExternalUrl(url);
        } else {
          session.notice = "No GitHub or Bitbucket remote found for this branch";
        }
      } catch (err) {
        deps.session.reportError(err);
      }
    },
  };
}
