import { NO_STATS } from "$lib/changes/rows";
import { repoTabContext, type RepoTab } from "$lib/repo/context";
import { RepoMenus, type RepoMenusDeps } from "$lib/repo/menus";
import { vi, type Mock } from "vitest";

type Fake<T> = { [K in keyof T]: T[K] extends (...args: infer A) => infer R ? Mock<(...args: A) => R> : T[K] };
export type FakeTab = { [K in keyof RepoTab]: Fake<RepoTab[K]> };
export type FakeTabParts = { [K in keyof RepoTab]?: Partial<Fake<RepoTab[K]>> };

/** A reactive part whose unspecified methods become cached `vi.fn()` mocks on first access. */
function part(defaults: object = {}, over: object = {}): object {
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
      {
        id: 1,
        opened: { id: 1, root: "C:/r" },
        root: "C:/r",
        midway: false,
        status: null,
        branchName: "",
        rebasing: null,
        merging: null,
        sequencer: null,
        busy: false,
        stopped: null,
        lastAction: null,
        nextRedo: null,
        revision: 0,
      },
      parts.session,
    ),
    nav: part(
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
      {
        pending: new Map(),
        landed: new Set(),
        pullAfterCommit: false,
      },
      parts.actions,
    ),
    commands: part(
      {
        can: {},
      },
      parts.commands,
    ),
    menus: part({ refs: () => new RepoMenus(tab as unknown as RepoMenusDeps).refs() }, parts.menus),
    extras: part(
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
      {
        planning: null,
        done: null,
      },
      parts.edits,
    ),
    conflicts: part(
      {
        view: null,
      },
      parts.conflicts,
    ),
    watch: part(
      {
        radar: null,
      },
      parts.watch,
    ),
    follow: part(
      {
        waiting: null,
        offers: [],
      },
      parts.follow,
    ),
  } as unknown as FakeTab;
  return { tab, context: repoTabContext(tab as unknown as RepoTab) };
}
