<script lang="ts" module>
  import type { IgnoreScope, PullStrategy, ResetMode, Status } from "$lib/api";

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
</script>

<script lang="ts">
  import BranchDialog from "$lib/components/dialogs/BranchDialog.svelte";
  import CherryPickDialog from "$lib/components/dialogs/CherryPickDialog.svelte";
  import ConfirmDialog from "$lib/components/dialogs/ConfirmDialog.svelte";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import IgnoreDialog from "$lib/components/dialogs/IgnoreDialog.svelte";
  import LfsDownloadsDialog from "$lib/components/lfs/LfsDownloadsDialog.svelte";
  import MergeDialog from "$lib/components/dialogs/MergeDialog.svelte";
  import PullStrategyDialog from "$lib/components/dialogs/PullStrategyDialog.svelte";
  import PushDialog from "$lib/components/dialogs/PushDialog.svelte";
  import RebaseDialog from "$lib/components/dialogs/RebaseDialog.svelte";
  import ResetDialog from "$lib/components/dialogs/ResetDialog.svelte";
  import StashDialog from "$lib/components/dialogs/StashDialog.svelte";
  import TagDialog from "$lib/components/dialogs/TagDialog.svelte";

  let {
    ask = $bindable(),
    repoId,
    repoName,
    branchName,
    status,
    busy,
    locksSupported,
    on,
  }: {
    ask: Ask | null;
    repoId: number;
    repoName: string;
    branchName: string;
    status: Status;
    busy: boolean;
    locksSupported: boolean;
    on: DialogActions;
  } = $props();

  const dirty = $derived(status.entries.length > 0);
  const close = () => (ask = null);

  /** Closes the `kind` dialog, then runs what it asked for with the ask as it was. */
  function then<K extends Ask["kind"], A extends unknown[]>(kind: K, run: (ask: AskOf<K>, ...args: A) => void) {
    return (...args: A) => {
      const current = ask;
      if (current?.kind !== kind) {
        return;
      }
      close();
      run(current as AskOf<K>, ...args);
    };
  }
</script>

{#if ask?.kind === "merge"}
  <MergeDialog {repoId} branch={ask.rev} label={ask.label} into={branchName} {dirty} {busy} onmerge={then("merge", on.merge)} oncancel={close} />
{:else if ask?.kind === "rebase"}
  <RebaseDialog {repoId} onto={ask.onto} branch={branchName} {dirty} {busy} onrebase={then("rebase", on.rebase)} oncancel={close} />
{:else if ask?.kind === "pull"}
  <PullStrategyDialog ahead={ask.ahead} behind={ask.behind} upstream={ask.upstream} {busy} onpull={then("pull", on.pull)} oncancel={close} />
{:else if ask?.kind === "push"}
  <PushDialog {repoId} initialForce={ask.initialForce} {locksSupported} {busy} onpush={then("push", on.push)} oncancel={close} />
{:else if ask?.kind === "branch"}
  <BranchDialog
    mode={ask.mode}
    currentName={ask.currentName}
    atLabel={ask.atLabel}
    remoteBranch={ask.remoteBranch}
    startName={ask.name}
    {busy}
    onsubmit={then("branch", on.branch)}
    oncancel={close}
  />
{:else if ask?.kind === "deleteBranch" && ask.type === "remote"}
  <ConfirmDialog
    title="Delete remote branch {ask.remote}/{ask.branch}?"
    confirm="Delete remote branch"
    hint="Irreversible remotely"
    bad
    {busy}
    onconfirm={then("deleteBranch", on.deleteBranch)}
    oncancel={close}
  >
    Deletes <b>{ask.branch}</b> on <b>{ask.remote}</b>. This removes the branch from the remote immediately and cannot be undone with Ctrl+Z.
  </ConfirmDialog>
{:else if ask?.kind === "deleteBranch"}
  <ConfirmDialog
    title="Force-delete unmerged branch {ask.branch}?"
    confirm="Force delete"
    hint="Undoable with Ctrl+Z"
    {busy}
    onconfirm={then("deleteBranch", on.deleteBranch)}
    oncancel={close}
  >
    <b>{ask.branch}</b> has commits that aren't merged into your current branch. Force-deleting removes the branch pointer (undoable with Ctrl+Z).
  </ConfirmDialog>
{:else if ask?.kind === "deleteRemoteTag"}
  <ConfirmDialog
    title="Delete tag {ask.tag} on {ask.remote}?"
    confirm="Delete remote tag"
    hint="Irreversible remotely"
    bad
    {busy}
    onconfirm={then("deleteRemoteTag", on.deleteRemoteTag)}
    oncancel={close}
  >
    Deletes <b>{ask.tag}</b> on <b>{ask.remote}</b> for everyone, at once. Ctrl+Z can't bring it back; your local tag stays.
  </ConfirmDialog>
{:else if ask?.kind === "forceUnlock"}
  <ConfirmDialog
    title="Break {ask.owner}'s lock?"
    confirm="Force unlock"
    hint="Can't be undone"
    bad
    {busy}
    onconfirm={then("forceUnlock", on.forceUnlock)}
    oncancel={close}
  >
    <b>{ask.owner}</b> has <code>{ask.path}</code> locked and may be working on it. Once the lock is broken, someone else can push the file over their changes.
  </ConfirmDialog>
{:else if ask?.kind === "reset"}
  <ResetDialog branch={branchName} shortId={ask.shortId} subject={ask.subject} {dirty} {busy} onreset={then("reset", on.reset)} oncancel={close} />
{:else if ask?.kind === "sequencer"}
  <CherryPickDialog
    {repoId}
    commit={ask.id}
    shortId={ask.shortId}
    subject={ask.subject}
    branch={branchName}
    kind={ask.op}
    {busy}
    onconfirm={then("sequencer", on.sequencer)}
    oncancel={close}
  />
{:else if ask?.kind === "stash"}
  <StashDialog
    branch={branchName}
    paths={ask.paths}
    hasUntracked={status.entries.some((e) => e.kind === "untracked")}
    onlyUntracked={dirty && status.entries.every((e) => e.kind === "untracked")}
    {busy}
    onsave={then("stash", on.stash)}
    oncancel={close}
  />
{:else if ask?.kind === "ignore"}
  <IgnoreDialog path={ask.path} {busy} onignore={then("ignore", on.ignore)} oncancel={close} />
{:else if ask?.kind === "lfs"}
  <LfsDownloadsDialog {repoId} {repoName} oncancel={close} />
{:else if ask?.kind === "tag"}
  <TagDialog targetLabel={ask.targetLabel} {busy} onsubmit={then("tag", on.tag)} oncancel={close} />
{:else if ask?.kind === "openAssets"}
  <Dialog title="Unity Editor is open" oncancel={close}>
    <p class="ab">
      <code>Temp/UnityLockfile</code> is present and <b>{ask.label}</b> updates files inside
      <code>Assets/</code>. Modifying Assets while Unity is running can trigger broken asset reloads or lock errors.
    </p>
    {#snippet actions()}
      <button type="button" class="pri" onclick={then("openAssets", (a) => a.run())}>Proceed anyway</button>
    {/snippet}
  </Dialog>
{/if}
