import { openExternalUrl, remoteList, type LfsLock, type ProposalSummary, type StackLevel, type Status, type UnreadableProposal, type WorktreeInfo } from "$lib/api";
import { rev, WORKING_COPY } from "$lib/compare/points";
import { grouped, type MenuContent, type MenuItem } from "$lib/components/ContextMenu.svelte";
import { launchItems } from "$lib/launch";
import { branchMenu } from "$lib/refs/menus";
import { plural } from "$lib/text";
import type { RepoActions } from "./actions.svelte";

/** A "Copy …" entry; a failed copy shows in the repo's banner. */
function copy(actions: RepoActions, label: string, text: string): MenuItem {
  return {
    label,
    run: () => {
      navigator.clipboard.writeText(text).catch((err) => actions.reportError(`Couldn't copy: ${err}`));
    },
  };
}

export function unreadableMenu(actions: RepoActions, proposal: UnreadableProposal): MenuContent {
  return {
    title: "Unreadable proposal",
    detail: proposal.reason,
    items: grouped(
      [copy(actions, "Copy the proposal's id", proposal.id)],
      [{ label: "Remove", danger: true, why: actions.waiting, run: () => void actions.removeUnreadableProposal(proposal.id) }],
    ),
  };
}

/** `ids`: the proposals selected in the Inbox, when `proposal` is one of several. */
export function proposalMenu(actions: RepoActions, proposal: ProposalSummary, ids: string[] = [proposal.id]): MenuContent {
  const reject: MenuItem = {
    label: ids.length > 1 ? `Reject these ${ids.length}` : "Reject",
    danger: true,
    why: actions.waiting,
    run: () => void actions.rejectProposals(ids),
  };
  if (ids.length > 1) {
    return { title: plural(ids.length, "proposal"), items: [reject] };
  }
  const show = actions.fromDrawer(actions.showProposal);
  return {
    title: proposal.message.split(/\r?\n/, 1)[0],
    detail: proposal.agent,
    items: grouped(
      [
        { label: "Review", run: () => show(proposal.id) },
        { label: "Approve…", why: actions.waiting, run: () => show(proposal.id, "approve") },
        { label: "Ask for changes…", why: actions.waiting, run: () => show(proposal.id, "changes") },
      ],
      [{ label: "Show in history", run: () => actions.revealInGraph(proposal.commitId) }, copy(actions, "Copy the proposal's id", proposal.id)],
      [reject],
    ),
  };
}

export function worktreeMenu(actions: RepoActions, worktree: WorktreeInfo): MenuContent {
  const { path, dirtyCount } = worktree;
  return {
    title: worktree.branch ?? path.split(/[\\/]/).pop() ?? path,
    detail: dirtyCount ? plural(dirtyCount, "change") : undefined,
    items: grouped(
      [
        {
          label: "Propose its changes",
          why: actions.blocked ?? (dirtyCount ? null : "no changes"),
          run: () => void actions.proposeWorktree(worktree),
        },
      ],
      [...launchItems(path, null, actions.reportError), copy(actions, "Copy path", path)],
    ),
  };
}

/** `path`: the branch folder's, its last slash included. */
export function branchFolderMenu(actions: RepoActions, path: string, open: boolean, toggle: () => void): MenuContent {
  return {
    title: path,
    items: [
      { label: `New branch in ${path}…`, why: actions.blocked, run: () => actions.openBranchCreate(undefined, path) },
      { label: open ? "Fold" : "Unfold", run: toggle },
    ],
  };
}

/** A stack's level: its branch's menu, its pull request against the level below. */
export function stackLevelMenu(actions: RepoActions, level: StackLevel): MenuContent | null {
  const branch = actions.localBranch(level.branch);
  const url = level.prUrl;
  return branch && branchMenu({ ...actions.refs(), onopenpr: url ? () => actions.openStackPr(url) : undefined }, branch);
}

export function stackMenu(actions: RepoActions, root: string, levels: StackLevel[]): MenuContent {
  const top = levels[levels.length - 1];
  const stale = levels.some((l) => l.needsRestack);
  return {
    title: `Stack on ${root}`,
    detail: plural(levels.length, "branch", "branches"),
    items: [{ label: "Restack", why: actions.blocked ?? (stale ? null : "already up to date"), run: () => void actions.runRestack(top.branch, root) }],
  };
}

export function lockMenu(actions: RepoActions, lock: LfsLock): MenuContent {
  return {
    title: lock.path.slice(lock.path.lastIndexOf("/") + 1),
    detail: lock.ours ? "locked by you" : `locked by ${lock.owner}`,
    items: grouped(
      [{ label: lock.ours ? "Unlock" : "Force unlock…", danger: !lock.ours, why: actions.waiting, run: () => actions.unlockFile(lock.path, !lock.ours) }],
      launchItems(actions.root, lock.path, actions.reportError),
    ),
  };
}

export async function remoteMenu(actions: RepoActions, repoId: number, name: string): Promise<MenuContent> {
  const remotes = await remoteList(repoId);
  const remote = remotes.find((r) => r.name === name);
  const web = remote?.web;
  return {
    title: name,
    detail: web ? new URL(web).host : undefined,
    items: grouped(
      [{ label: remotes.length > 1 ? "Fetch every remote" : `Fetch ${name}`, hint: "Ctrl+Shift+F", run: actions.runFetch }],
      [
        ...(web ? [{ label: "Open on the web", external: true, run: () => void openExternalUrl(web).catch((err) => actions.reportError(String(err))) }] : []),
        ...(remote ? [copy(actions, "Copy URL", remote.url)] : []),
      ],
      [{ label: "Edit remote…", run: () => actions.openSettings("sec-remotes") }],
    ),
  };
}

/** The uncommitted changes as a whole. */
export function workingMenu(actions: RepoActions, status: Status): MenuContent {
  const { entries, head } = status;
  const none = entries.length ? null : "no changes";
  const allStaged = entries.every((e) => !e.worktree && e.kind !== "untracked");
  return {
    title: "Uncommitted changes",
    detail: entries.length ? plural(entries.length, "file") : undefined,
    items: grouped(
      [
        { label: "Commit…", why: none, run: actions.goToCommit },
        { label: "Stage everything", why: none ?? actions.blocked ?? (allStaged ? "already staged" : null), run: actions.stageEverything },
        { label: "Stash…", why: none ?? actions.blocked ?? (actions.can.stash ? null : "a history plan is open"), run: actions.runStash },
      ],
      head.kind === "unborn" ? [] : [{ label: "Compare with HEAD", why: none, run: () => actions.openCompare(rev("HEAD"), WORKING_COPY) }],
    ),
  };
}
