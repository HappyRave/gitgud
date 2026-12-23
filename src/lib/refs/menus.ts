import type { Branch, RefLabel, Remote, StashEntry, TagInfo } from "$lib/api";
import { midCut } from "$lib/graph/labels";
import { grouped, type MenuContent, type MenuItem } from "$lib/menu";
import type { StashRef } from "$lib/repo/detail";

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
  onstashapply?: (stash: StashRef) => void;
  onstashpop?: (stash: StashRef) => void;
  onstashdrop?: (stash: StashRef) => void;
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

/** Past `max` entries, the first `keep` and one that opens them all. */
function folded(items: MenuItem[], max: number, keep: number, more: string): MenuItem[] {
  return items.length > max ? [...items.slice(0, keep), { label: more, opens: () => ({ title: `${items.length}`, detail: "on this commit", items }) }] : items;
}

/** Every branch and tag on a commit: a click checks a local branch out or opens the ref's own menu. */
export function refsMenu(c: RefMenuContext, labels: RefLabel[], branches: Branch[], tags: TagInfo[]): MenuContent {
  const cut = (name: string) => midCut(name, 44);
  const local = labels.flatMap((l): MenuItem[] => {
    const b = l.kind === "branch" && branches.find((x) => x.name === l.name);
    if (!b) {
      return [];
    }
    const opens = () => branchMenu(c, b);
    const { oncheckout } = c;
    return b.current || c.blocked || !oncheckout
      ? [{ label: cut(b.name), hint: b.current ? "current branch" : undefined, opens }]
      : [{ label: cut(b.name), hint: "check out", opens, run: () => oncheckout(b.name) }];
  });
  const tagged = labels.flatMap((l): MenuItem[] => {
    const t = l.kind === "tag" && tags.find((x) => x.name === l.name);
    return t ? [{ label: cut(t.name), hint: t.annotated ? "tag · annotated" : "tag", opens: () => tagMenu(c, t) }] : [];
  });
  const remote = c.remotes.map((r) => ({
    name: r.name,
    items: labels.flatMap((l): MenuItem[] =>
      l.kind === "remote" && r.branches.includes(l.name) ? [{ label: cut(l.name), opens: () => remoteBranchMenu(c, l.name, r.name) }] : [],
    ),
  }));
  const total = local.length + tagged.length + remote.reduce((n, r) => n + r.items.length, 0);
  return {
    title: total === 1 ? "1 ref" : `${total} refs`,
    detail: "on this commit",
    items: grouped(
      folded(local, 10, 8, `${local.length - 8} more branches`),
      folded(tagged, 5, 4, `${tagged.length - 4} more tags`),
      ...remote.map((r) => folded(r.items, 4, 0, `${r.items.length} branches on ${r.name}`)),
    ),
  };
}

export function stashMenu(c: RefMenuContext, entry: StashRef & Pick<StashEntry, "message">): MenuContent {
  return {
    title: entry.message,
    detail: `stash@{${entry.index}}`,
    items: grouped(
      [
        ...when(c.onstashpop, (run) => ({ label: "Pop", why: c.blocked, run: () => run(entry) })),
        ...when(c.onstashapply, (run) => ({ label: "Apply, and keep it", why: c.blocked, run: () => run(entry) })),
      ],
      when(c.onstashdrop, (run) => ({ label: "Drop", danger: true, why: c.waiting, run: () => run(entry) })),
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
