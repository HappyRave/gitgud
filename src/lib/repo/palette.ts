import type { PaletteCommand } from "$lib/palette";

/** What the command palette can do in the shown repo. */
export interface PaletteRepoActions {
  branches: { name: string; current: boolean }[];
  canPull: boolean;
  canPush: boolean;
  canStash: boolean;
  canUndo: boolean;
  canRedo: boolean;
  canFetch?: boolean;
  canNewBranch?: boolean;
  canFind?: boolean;
  canBranchOps?: boolean;
  onfetch: () => void;
  onpull: () => void;
  onpush: () => void;
  onstash: () => void;
  onundo: () => void;
  onredo: () => void;
  onnewbranch: () => void;
  oncheckout: (branch: string) => void;
  onmerge: (branch: string) => void;
  onrebase: (branch: string) => void;
  ondeletebranch: (branch: string) => void;
  onfind: () => void;
  onoplog: () => void;
  /** Opens the sidebar drawer; only while the window is too narrow for the sidebar. */
  onsidebar?: () => void;
  oncreatetag?: () => void;
  onoptimizegraph?: () => void;
  onlfsdownloads?: () => void;
  oncompare?: () => void;
  /** Show in Explorer / Open terminal / Open in editor for the repo. */
  launch?: { label: string; disabled?: boolean; run?: () => void }[];
}

export function repoCommands(repo: PaletteRepoActions): PaletteCommand[] {
  const noBranchOps = repo.canBranchOps === false;
  const commands: PaletteCommand[] = [
    { id: "fetch", label: "Fetch all remotes", git: "git fetch --all", hint: "Ctrl+Shift+F", disabled: repo.canFetch === false, run: repo.onfetch },
    { id: "pull", label: "Pull current branch", git: "git pull", hint: "Ctrl+Shift+L", disabled: !repo.canPull, run: repo.onpull },
    { id: "push", label: "Push current branch", git: "git push", hint: "Ctrl+Shift+P", disabled: !repo.canPush, run: repo.onpush },
    { id: "stash", label: "Stash uncommitted changes…", git: "git stash push", disabled: !repo.canStash, run: repo.onstash },
    { id: "checkout", label: "Checkout branch…", git: "git switch <branch>", disabled: noBranchOps, onbranch: repo.oncheckout },
    { id: "merge", label: "Merge branch into HEAD…", git: "git merge <branch>", disabled: noBranchOps, onbranch: repo.onmerge },
    { id: "rebase", label: "Rebase current branch onto…", git: "git rebase <branch>", disabled: noBranchOps, onbranch: repo.onrebase },
    { id: "new-branch", label: "Create new branch…", git: "git switch -c", hint: "Ctrl+B", disabled: repo.canNewBranch === false, run: repo.onnewbranch },
    { id: "new-tag", label: "Create tag…", git: "git tag", run: repo.oncreatetag },
    { id: "delete-branch", label: "Delete branch…", git: "git branch -d", disabled: noBranchOps, onbranch: repo.ondeletebranch },
    { id: "find", label: "Find in commit graph", hint: "Ctrl+F", disabled: repo.canFind === false, run: repo.onfind },
    { id: "oplog", label: "Toggle operation history (Op log)", hint: "Ctrl+3", run: repo.onoplog },
    { id: "sidebar", label: "Show sidebar: branches, remotes, stashes", hint: "Ctrl+Shift+B", run: repo.onsidebar },
    { id: "optimize-graph", label: "Optimize commit-graph cache", git: "git commit-graph write", run: repo.onoptimizegraph },
    ...(repo.launch ?? []).map((l, i) => ({ id: `launch-${i}`, label: l.label, disabled: l.disabled, run: l.run })),
    { id: "compare", label: "Compare two branches, tags or commits…", git: "git diff A...B", run: repo.oncompare },
    { id: "lfs-downloads", label: "LFS downloads: choose what to download…", git: "git lfs pull", run: repo.onlfsdownloads },
    { id: "undo", label: "Undo last repository action", hint: "Ctrl+Z", disabled: !repo.canUndo, run: repo.onundo },
    { id: "redo", label: "Redo last undone action", hint: "Ctrl+Y", disabled: !repo.canRedo, run: repo.onredo },
  ];
  // Some only run in some repos or window sizes.
  return commands.filter((c) => c.run || c.onbranch);
}
