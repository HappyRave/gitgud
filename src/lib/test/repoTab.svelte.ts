import { ProposedMessages } from "$lib/changes/proposedMessages.svelte";
import { NO_STATS } from "$lib/changes/rows";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { HistoryEdits } from "$lib/plan/edits.svelte";
import { RepoCommands } from "$lib/repo/commands.svelte";
import { repoTabContext, type RepoTab } from "$lib/repo/context";
import { RepoExtras } from "$lib/repo/extras.svelte";
import { RepoMenus, type RepoMenusDeps } from "$lib/repo/menus";
import { RepoNavigation } from "$lib/repo/navigation.svelte";
import { RepoSession } from "$lib/repo/session.svelte";
import { vi, type Mock } from "vitest";

type Fake<T> = { [K in keyof T]: T[K] extends (...args: infer A) => infer R ? Mock<(...args: A) => R> : T[K] };
export type FakeTab = { [K in keyof RepoTab]: Fake<RepoTab[K]> };
export type FakeTabParts = { [K in keyof RepoTab]?: Partial<Fake<RepoTab[K]>> };

/** State a component read that no test gave a value: a mock function in its place would pass for a set one. */
const isState = (part: { prototype: object } | null, key: string) => {
  const own = part && Object.getOwnPropertyDescriptor(part.prototype, key);
  return !!own && typeof own.value !== "function";
};

/** A reactive part whose unspecified methods become cached `vi.fn()` mocks on first access. */
function part(real: { prototype: object } | null, defaults: object = {}, over: object = {}): object {
  const state = $state<Record<PropertyKey, unknown>>({ ...defaults, ...over });
  const auto: Record<PropertyKey, unknown> = {};
  return new Proxy(state, {
    get(target, key, receiver) {
      if (typeof key === "symbol" || key === "then") {
        return Reflect.get(target, key, receiver);
      }
      if (key in target) {
        return Reflect.get(target, key, receiver);
      }
      if (isState(real, key)) {
        throw new Error(`fakeRepoTab: give \`${key}\` a value`);
      }
      return (auto[key] ??= vi.fn());
    },
    set(target, key, value, receiver) {
      return Reflect.set(target, key, value, receiver);
    },
  });
}

/** A reactive repo tab for components under test: `parts` sets members, the rest are defaults or mocks. */
export function fakeRepoTab(parts: FakeTabParts = {}): { tab: FakeTab; context: Map<symbol, RepoTab> } {
  const tab: FakeTab = {
    session: part(
      RepoSession,
      {
        id: 1,
        opened: { id: 1, root: "C:/r" },
        root: "C:/r",
        midway: false,
        status: null,
        reading: false,
        branchName: "",
        rebasing: null,
        merging: null,
        sequencer: null,
        busy: false,
        stopped: null,
        lastAction: null,
        undoDrift: null,
        nextRedo: null,
        proposed: new ProposedMessages(),
        revision: 0,
      },
      parts.session,
    ),
    nav: part(
      RepoNavigation,
      {
        detail: null,
        inspector: "working",
        sideOpen: false,
        pickingBranch: false,
        selectedFile: null,
      },
      parts.nav,
    ),
    actions: part(
      null,
      {
        pending: new Map(),
        landed: new Set(),
        pullAfterCommit: false,
      },
      parts.actions,
    ),
    commands: part(
      RepoCommands,
      {
        can: {},
      },
      parts.commands,
    ),
    menus: part(RepoMenus, { refs: () => new RepoMenus(tab as unknown as RepoMenusDeps).refs() }, parts.menus),
    extras: part(
      RepoExtras,
      {
        branchData: null,
        hasRemote: false,
        currentBranch: null,
        stashList: [],
        branchError: null,
        stashError: null,
        refsRetries: 0,
        refreshingLocks: false,
        lfs: null,
        locks: [],
        locksSupported: false,
        tagList: [],
        activeProposals: [],
        unreadableProposals: [],
        linkedWorktrees: [],
        stackList: [],
        metaIssues: [],
        reversions: [],
        stats: NO_STATS,
        opLogBump: 0,
        opStats: null,
        reflogEntries: [],
      },
      parts.extras,
    ),
    edits: part(
      HistoryEdits,
      {
        planning: null,
        done: null,
      },
      parts.edits,
    ),
    conflicts: part(
      Conflicts,
      {
        view: null,
      },
      parts.conflicts,
    ),
    watch: part(
      OverlapWatch,
      {
        radar: null,
      },
      parts.watch,
    ),
    follow: part(
      LfsFollow,
      {
        waiting: null,
        offers: [],
      },
      parts.follow,
    ),
  } as unknown as FakeTab;
  return { tab, context: repoTabContext(tab as unknown as RepoTab) };
}
