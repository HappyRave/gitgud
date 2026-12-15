import type { Branch, Remote, StashEntry, TagInfo } from "$lib/api";
import { grouped, type MenuContent, type MenuItem } from "$lib/components/ContextMenu.svelte";

/** What the menus of branches, tags and stashes can do; an action left out leaves its entry out. */
export interface RefMenuContext {
  /** The checked-out branch, `null` on a detached HEAD. */
  current: string | null;
  remotes: Remote[];
  /** Why nothing can be written now, as a menu's reason. */
  waiting: string | null;
  /** As `waiting`, for what a stopped merge or rebase also blocks. */
  blocked: string | null;
  oncheckout?: (branch: string) => void;
  oncheckoutremote?: (remoteBranch: string) => void;
  onmerge?: (rev: string) => void;
  onrebase?: (onto: string) => void;
  oncompare?: (branch: string) => void;
  oncomparetag?: (tag: string) => void;
  oncreatebranch?: (at?: string) => void;
  onrenamebranch?: (branch: string) => void;
  ondeletebranch?: (branch: string, remote?: string) => void;
  onsetupstream?: (branch: string, upstream: string | null) => void;
  onopenpr?: (branch: string) => void;
  onstashapply?: (index: number) => void;
  onstashpop?: (index: number) => void;
  onstashdrop?: (index: number) => void;
  onselecttag?: (target: string) => void;
  onpushtag?: (remote: string, name: string) => void;
  ondeletetag?: (name: string) => void;
  ondeleteremotetag?: (remote: string, name: string) => void;
}

/** The entry, when its action exists. */
const when = <T>(action: T | undefined, item: (action: T) => MenuItem): MenuItem[] => (action ? [item(action)] : []);

function combine(c: RefMenuContext, rev: string): MenuItem[] {
  const into = c.current ?? "the current branch";
  const why = c.blocked ?? (c.current ? null : "no branch checked out");
  return [
    ...when(c.onmerge, (merge) => ({ label: `Merge into ${into}…`, why, run: () => merge(rev) })),
    ...when(c.onrebase, (rebase) => ({ label: `Rebase ${into} onto it…`, why, run: () => rebase(rev) })),
  ];
}

const compare = (c: RefMenuContext, branch: string): MenuItem[] =>
  c.current ? when(c.oncompare, (run) => ({ label: `Compare with ${c.current}`, run: () => run(branch) })) : [];

function upstream(c: RefMenuContext, branch: Branch): MenuItem[] {
  const { upstream } = branch;
  if (upstream) {
    return when(c.onsetupstream, (set) => ({ label: "Unset upstream", hint: upstream, why: c.waiting, run: () => set(branch.name, null) }));
  }
  const candidate = c.remotes.flatMap((r) => r.branches.filter((b) => b === `${r.name}/${branch.name}`))[0];
  return candidate
    ? when(c.onsetupstream, (set) => ({ label: "Set upstream", hint: candidate, why: c.waiting, run: () => set(branch.name, candidate) }))
    : [];
}

export function branchMenu(c: RefMenuContext, branch: Branch): MenuContent {
  const { name } = branch;
  const other = !branch.current;
  return {
    title: name,
    detail: other ? undefined : "current branch",
    items: grouped(
      other ? [...when(c.oncheckout, (run) => ({ label: "Check out", hint: "Dbl-click", why: c.blocked, run: () => run(name) })), ...compare(c, name)] : [],
      [...(other ? combine(c, name) : []), ...when(c.oncreatebranch, (run) => ({ label: "Branch…", why: c.blocked, run: () => run(name) }))],
      [
        ...when(c.onrenamebranch, (run) => ({ label: "Rename…", hint: "F2", why: c.blocked, run: () => run(name) })),
        ...upstream(c, branch),
        ...(branch.upstream || c.remotes.length ? when(c.onopenpr, (run) => ({ label: "Open pull request", external: true, run: () => run(name) })) : []),
      ],
      other ? when(c.ondeletebranch, (run) => ({ label: "Delete", hint: "Del", danger: true, why: c.blocked, run: () => run(name) })) : [],
    ),
  };
}

/** `branch` as git names it, its remote first: `origin/main`. */
export function remoteBranchMenu(c: RefMenuContext, branch: string, remote: string): MenuContent {
  return {
    title: branch,
    items: grouped(
      [...when(c.oncheckoutremote, (run) => ({ label: "Check out…", why: c.blocked, run: () => run(branch) })), ...compare(c, branch)],
      combine(c, branch),
      when(c.ondeletebranch, (run) => ({
        label: `Delete on ${remote}…`,
        danger: true,
        why: c.blocked,
        run: () => run(branch.slice(remote.length + 1), remote),
      })),
    ),
  };
}

export function stashMenu(c: RefMenuContext, entry: Pick<StashEntry, "index" | "message">): MenuContent {
  return {
    title: entry.message,
    detail: `stash@{${entry.index}}`,
    items: grouped(
      [
        ...when(c.onstashpop, (run) => ({ label: "Pop", why: c.blocked, run: () => run(entry.index) })),
        ...when(c.onstashapply, (run) => ({ label: "Apply, and keep it", why: c.blocked, run: () => run(entry.index) })),
      ],
      when(c.onstashdrop, (run) => ({ label: "Drop", danger: true, why: c.waiting, run: () => run(entry.index) })),
    ),
  };
}

export function tagMenu(c: RefMenuContext, tag: TagInfo): MenuContent {
  return {
    title: tag.name,
    detail: tag.shortTarget,
    items: grouped(
      [
        ...when(c.onselecttag, (run) => ({ label: "Show in history", run: () => run(tag.target) })),
        ...when(c.oncomparetag, (run) => ({ label: `Compare with ${c.current ?? "HEAD"}`, run: () => run(tag.name) })),
      ],
      c.remotes.flatMap((r) => when(c.onpushtag, (run) => ({ label: `Push to ${r.name}`, why: c.waiting, run: () => run(r.name, tag.name) }))),
      [
        ...when(c.ondeletetag, (run) => ({ label: "Delete", danger: true, why: c.waiting, run: () => run(tag.name) })),
        ...c.remotes.flatMap((r) =>
          when(c.ondeleteremotetag, (run) => ({ label: `Delete on ${r.name}…`, danger: true, why: c.waiting, run: () => run(r.name, tag.name) })),
        ),
      ],
    ),
  };
}
