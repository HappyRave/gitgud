<script lang="ts" module>
  import type { PullStrategy, ResetMode, Status } from "$lib/api";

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
      }
    | { kind: "deleteBranch"; type: "remote" | "forceLocal"; branch: string; remote?: string | null }
    | { kind: "reset"; id: string; shortId: string; subject: string }
    | { kind: "sequencer"; op: "cherryPick" | "revert"; id: string; shortId: string; subject: string }
    | { kind: "stash" }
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
    reset: (ask: AskOf<"reset">, mode: ResetMode) => void;
    sequencer: (ask: AskOf<"sequencer">) => void;
    stash: (ask: AskOf<"stash">, message: string | null, includeUntracked: boolean) => void;
    tag: (ask: AskOf<"tag">, name: string, message: string | null) => void;
  }
</script>

<script lang="ts">
  import BranchDialog from "$lib/components/BranchDialog.svelte";
  import CherryPickDialog from "$lib/components/CherryPickDialog.svelte";
  import DeleteBranchDialog from "$lib/components/DeleteBranchDialog.svelte";
  import Dialog from "$lib/components/Dialog.svelte";
  import LfsDownloadsDialog from "$lib/components/LfsDownloadsDialog.svelte";
  import MergeDialog from "$lib/components/MergeDialog.svelte";
  import PullStrategyDialog from "$lib/components/PullStrategyDialog.svelte";
  import PushDialog from "$lib/components/PushDialog.svelte";
  import RebaseDialog from "$lib/components/RebaseDialog.svelte";
  import ResetDialog from "$lib/components/ResetDialog.svelte";
  import StashDialog from "$lib/components/StashDialog.svelte";
  import TagDialog from "$lib/components/TagDialog.svelte";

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
    {busy}
    onsubmit={then("branch", on.branch)}
    oncancel={close}
  />
{:else if ask?.kind === "deleteBranch"}
  <DeleteBranchDialog kind={ask.type} branch={ask.branch} remote={ask.remote} {busy} onconfirm={then("deleteBranch", on.deleteBranch)} oncancel={close} />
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
    hasUntracked={status.entries.some((e) => e.kind === "untracked")}
    onlyUntracked={dirty && status.entries.every((e) => e.kind === "untracked")}
    {busy}
    onsave={then("stash", on.stash)}
    oncancel={close}
  />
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
