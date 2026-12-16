import { openExternalUrl, remoteList, type LfsLock, type ProposalSummary, type StackLevel, type Status, type UnreadableProposal, type WorktreeInfo } from "$lib/api";
import { grouped, type MenuContent, type MenuItem } from "$lib/components/ContextMenu.svelte";
import { launchItems } from "$lib/launch";
import { branchMenu } from "$lib/refs/menus";
import { fileName, plural } from "$lib/text";
import type { RepoMenus } from "./menus";

/** A "Copy …" entry; a failed copy shows in the repo's banner. */
function copy({ deps }: RepoMenus, label: string, text: string): MenuItem {
  return {
    label,
    run: () => {
      navigator.clipboard.writeText(text).catch((err) => deps.session.reportError(`Couldn't copy: ${err}`));
    },
  };
}

export function unreadableMenu(menus: RepoMenus, proposal: UnreadableProposal): MenuContent {
  return {
    title: "Unreadable proposal",
    detail: proposal.reason,
    items: grouped(
      [copy(menus, "Copy the proposal's id", proposal.id)],
      [{ label: "Remove", danger: true, why: menus.waiting, run: () => void menus.deps.actions.removeUnreadableProposal(proposal.id) }],
    ),
  };
}

/** `ids`: the proposals selected in the Inbox, when `proposal` is one of several. */
export function proposalMenu(menus: RepoMenus, proposal: ProposalSummary, ids: string[] = [proposal.id]): MenuContent {
  const { nav, actions } = menus.deps;
  const reject: MenuItem = {
    label: ids.length > 1 ? `Reject these ${ids.length}` : "Reject",
    danger: true,
    why: menus.waiting,
    run: () => void actions.rejectProposals(ids),
  };
  if (ids.length > 1) {
    return { title: plural(ids.length, "proposal"), items: [reject] };
  }
  const show = nav.fromDrawer(nav.showProposal);
  return {
    title: proposal.message.split(/\r?\n/, 1)[0],
    detail: proposal.agent,
    items: grouped(
      [
        { label: "Review", run: () => show(proposal.id) },
        { label: "Approve…", why: menus.waiting, run: () => show(proposal.id, "approve") },
        { label: "Ask for changes…", why: menus.waiting, run: () => show(proposal.id, "changes") },
      ],
      [{ label: "Show in history", run: () => nav.revealInGraph(proposal.commitId) }, copy(menus, "Copy the proposal's id", proposal.id)],
      [reject],
    ),
  };
}

export function worktreeMenu(menus: RepoMenus, worktree: WorktreeInfo): MenuContent {
  const { session, actions } = menus.deps;
  const { path, dirtyCount } = worktree;
  return {
    title: worktree.branch ?? path.split(/[\\/]/).pop() ?? path,
    detail: dirtyCount ? plural(dirtyCount, "change") : undefined,
    items: grouped(
      [
        {
          label: "Propose its changes",
          why: menus.blocked ?? (dirtyCount ? null : "no changes"),
          run: () => void actions.proposeWorktree(worktree),
        },
      ],
      [...launchItems(path, null, session.reportError), copy(menus, "Copy path", path)],
    ),
  };
}

/** `path`: the branch folder's, its last slash included. */
export function branchFolderMenu(menus: RepoMenus, path: string, open: boolean, toggle: () => void): MenuContent {
  return {
    title: path,
    items: [
      { label: `New branch in ${path}…`, why: menus.blocked, run: () => menus.deps.nav.openBranchCreate(undefined, path) },
      { label: open ? "Fold" : "Unfold", run: toggle },
    ],
  };
}

/** A stack's level: its branch's menu, its pull request against the level below. */
export function stackLevelMenu(menus: RepoMenus, level: StackLevel): MenuContent | null {
  const { extras, actions } = menus.deps;
  const branch = extras.localBranch(level.branch);
  const url = level.prUrl;
  return branch && branchMenu({ ...menus.refs(), onopenpr: url ? () => actions.openStackPr(url) : undefined }, branch);
}

export function stackMenu(menus: RepoMenus, root: string, levels: StackLevel[]): MenuContent {
  const top = levels[levels.length - 1];
  const stale = levels.some((l) => l.needsRestack);
  return {
    title: `Stack on ${root}`,
    detail: plural(levels.length, "branch", "branches"),
    items: [{ label: "Restack", why: menus.blocked ?? (stale ? null : "already up to date"), run: () => void menus.deps.actions.runRestack(top.branch, root) }],
  };
}

export function lockMenu(menus: RepoMenus, lock: LfsLock): MenuContent {
  const { session, actions } = menus.deps;
  return {
    title: fileName(lock.path),
    detail: lock.ours ? "locked by you" : `locked by ${lock.owner}`,
    items: grouped(
      [{ label: lock.ours ? "Unlock" : "Force unlock…", danger: !lock.ours, why: menus.waiting, run: () => actions.unlockFile(lock.path, !lock.ours) }],
      launchItems(session.root, lock.path, session.reportError),
    ),
  };
}

export async function remoteMenu(menus: RepoMenus, repoId: number, name: string): Promise<MenuContent> {
  const { session, nav, commands } = menus.deps;
  const remotes = await remoteList(repoId);
  const remote = remotes.find((r) => r.name === name);
  const web = remote?.web;
  return {
    title: name,
    detail: web ? new URL(web).host : undefined,
    items: grouped(
      [{ label: remotes.length > 1 ? "Fetch every remote" : `Fetch ${name}`, hint: "Ctrl+Shift+F", run: commands.runFetch }],
      [
        ...(web ? [{ label: "Open on the web", external: true, run: () => void openExternalUrl(web).catch(session.reportError) }] : []),
        ...(remote ? [copy(menus, "Copy URL", remote.url)] : []),
      ],
      [{ label: "Edit remote…", run: () => nav.openSettings("sec-remotes") }],
    ),
  };
}

/** The uncommitted changes as a whole. */
export function workingMenu(menus: RepoMenus, status: Status): MenuContent {
  const { nav, actions, commands } = menus.deps;
  const { entries, head } = status;
  const none = entries.length ? null : "no changes";
  const allStaged = entries.every((e) => !e.worktree && e.kind !== "untracked");
  return {
    title: "Uncommitted changes",
    detail: entries.length ? plural(entries.length, "file") : undefined,
    items: grouped(
      [
        { label: "Commit…", why: none, run: nav.goToCommit },
        { label: "Stage everything", why: none ?? menus.blocked ?? (allStaged ? "already staged" : null), run: actions.stageEverything },
        { label: "Stash…", why: none ?? menus.blocked ?? (commands.can.stash ? null : "a history plan is open"), run: commands.runStash },
      ],
      head.kind === "unborn" ? [] : [{ label: "Compare with HEAD", why: none, run: () => nav.compareWithHead() }],
    ),
  };
}
