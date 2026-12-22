export interface PaletteBranch {
  name: string;
  current: boolean;
}

/** What the command palette can do in the shown repo. */
export interface PaletteRepoActions {
  branches: PaletteBranch[];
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
