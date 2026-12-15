import { describe, expect, it, vi } from "vitest";
import type { Branch } from "$lib/api";
import type { MenuContent } from "$lib/components/ContextMenu.svelte";
import { branchMenu, remoteBranchMenu, stashMenu, tagMenu, type RefMenuContext } from "./menus";

const context = (over: Partial<RefMenuContext> = {}): RefMenuContext => ({
  current: "main",
  remotes: [{ name: "origin", branches: ["origin/main", "origin/feature/max/menu"] }],
  waiting: null,
  blocked: null,
  oncheckout: vi.fn(),
  oncheckoutremote: vi.fn(),
  onmerge: vi.fn(),
  onrebase: vi.fn(),
  oncompare: vi.fn(),
  oncomparetag: vi.fn(),
  oncreatebranch: vi.fn(),
  onrenamebranch: vi.fn(),
  ondeletebranch: vi.fn(),
  onsetupstream: vi.fn(),
  onopenpr: vi.fn(),
  onstashapply: vi.fn(),
  onstashpop: vi.fn(),
  onstashdrop: vi.fn(),
  onselecttag: vi.fn(),
  onpushtag: vi.fn(),
  ondeletetag: vi.fn(),
  ondeleteremotetag: vi.fn(),
  ...over,
});

const branch = (over: Partial<Branch> = {}): Branch => ({ name: "feature/max/menu", current: false, upstream: null, ahead: 0, behind: 0, ...over });

/** The menu as text: its heading, then one line per group. */
const shape = (menu: MenuContent) => [
  [menu.title, menu.detail].filter(Boolean).join(" · "),
  ...menu.items.reduce<string[]>((lines, i) => (i.group || !lines.length ? [...lines, i.label] : [...lines.slice(0, -1), `${lines.at(-1)} | ${i.label}`]), []),
];

describe("ref menus", () => {
  it("names a branch once, above its groups", () => {
    expect(shape(branchMenu(context(), branch()))).toEqual([
      "feature/max/menu",
      "Check out | Compare with main",
      "Merge into main… | Rebase main onto it… | Branch…",
      "Rename… | Set upstream | Open pull request",
      "Delete",
    ]);
  });

  it("leaves out what makes no sense on the checked-out branch", () => {
    expect(shape(branchMenu(context(), branch({ name: "main", current: true, upstream: "origin/main" })))).toEqual([
      "main · current branch",
      "Branch…",
      "Rename… | Unset upstream | Open pull request",
    ]);
  });

  it("says why an entry can't run", () => {
    const why = (c: RefMenuContext) => branchMenu(c, branch()).items.flatMap((i) => (i.why ? [`${i.label} ${i.why}`] : []));
    expect(why(context({ current: null }))).toEqual([
      "Merge into the current branch… no branch checked out",
      "Rebase the current branch onto it… no branch checked out",
    ]);
    expect(why(context({ blocked: "a merge is in progress" }))).toHaveLength(6);
  });

  it("acts on the branch it was opened on", () => {
    const c = context();
    const run = (menu: MenuContent, label: string) => menu.items.find((i) => i.label === label)?.run();
    run(branchMenu(c, branch()), "Set upstream");
    expect(c.onsetupstream).toHaveBeenCalledWith("feature/max/menu", "origin/feature/max/menu");
    run(remoteBranchMenu(c, "origin/feature/max/menu", "origin"), "Delete on origin…");
    expect(c.ondeletebranch).toHaveBeenCalledWith("feature/max/menu", "origin");
  });

  it("groups the remote branch, stash and tag menus the same way", () => {
    expect(shape(remoteBranchMenu(context(), "origin/main", "origin"))).toEqual([
      "origin/main",
      "Check out… | Compare with main",
      "Merge into main… | Rebase main onto it…",
      "Delete on origin…",
    ]);
    const stash = { index: 1, shortId: "s", id: "s", parentId: "b", baseId: "b", branch: "main", message: "WIP lighting", time: 0 };
    expect(shape(stashMenu(context(), stash))).toEqual(["WIP lighting · stash@{1}", "Pop | Apply, and keep it", "Drop"]);
    const tag = { name: "v1.0", target: "a".repeat(40), shortTarget: "aaaaaaa", annotated: false, message: null };
    expect(shape(tagMenu(context(), tag as never))).toEqual([
      "v1.0 · aaaaaaa",
      "Show in history | Compare with main",
      "Push to origin",
      "Delete | Delete on origin…",
    ]);
  });
});
