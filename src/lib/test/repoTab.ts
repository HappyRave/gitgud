import { vi, type Mock } from "vitest";
import { repoTabContext, type RepoTab } from "$lib/repo/context";

type Fake<T> = { [K in keyof T]: T[K] extends (...args: infer A) => infer R ? Mock<(...args: A) => R> : T[K] };
export type FakeTab = { [K in keyof RepoTab]: Fake<RepoTab[K]> };
type Parts = { [K in keyof RepoTab]?: Partial<Fake<RepoTab[K]>> };

/** A part whose every other member is a `vi.fn()`, made on first use. */
function part(over: object = {}): object {
  const target: Record<PropertyKey, unknown> = { ...over };
  return new Proxy(target, {
    get(t, key) {
      if (typeof key === "symbol" || key === "then" || key in t) {
        return t[key];
      }
      return (t[key] = vi.fn());
    },
  });
}

/** A repo tab for a component under test: `parts` sets members, the rest are mocks. */
export function fakeRepoTab(parts: Parts = {}): { tab: FakeTab; context: Map<symbol, RepoTab> } {
  const tab = {
    session: part(parts.session),
    nav: part(parts.nav),
    actions: part({ pending: new Map(), landed: new Set(), ...parts.actions }),
    commands: part({ can: {}, ...parts.commands }),
    menus: part(parts.menus),
    extras: part(parts.extras),
    edits: part(parts.edits),
    conflicts: part(parts.conflicts),
    watch: part(parts.watch),
  } as unknown as FakeTab;
  return { tab, context: repoTabContext(tab as unknown as RepoTab) };
}
