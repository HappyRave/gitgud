import { call } from "./client";

export type HostKind = "gitHub" | "bitbucket" | "gitLab" | "azureDevOps" | "codeberg" | "other" | "none";

export interface LibraryFolder {
  id: string;
  name: string;
  parentId: string | null;
  order: number;
}

export interface RepoSummary {
  path: string;
  missing: boolean;
  branch: string | null;
  detached: boolean;
  dirtyCount: number;
  untrackedCount: number;
  ahead: number;
  behind: number;
  fetchedAt: number | null;
  locksHeld: number;
  locksCheckedAt: number | null;
  lastActivity: number | null;
  host: HostKind;
  isUnity: boolean;
  checkedAt: number;
}

export interface LibraryRepo {
  id: string;
  name: string;
  path: string;
  folderId: string | null;
  pinned: boolean;
  order: number;
  lastOpened: number | null;
  cached: RepoSummary | null;
}

export interface OpenTabState {
  openPaths: string[];
  activePath: string | null;
}

export interface LibrarySnapshot {
  version: number;
  folders: LibraryFolder[];
  repos: LibraryRepo[];
  tabs: OpenTabState;
  undoAction: string | null;
  redoAction: string | null;
}

export interface AddRepoEntry {
  path: string;
  folderPath?: string | null;
  name?: string | null;
}

export interface ScannedRepo {
  name: string;
  path: string;
  alreadyInLibrary: boolean;
}

export interface ScanGroup {
  dir: string;
  suggestedFolder: string;
  repos: ScannedRepo[];
}

export interface GoneRepo {
  id: string;
  name: string;
  path: string;
}

export interface ScanResult {
  root: string;
  totalFound: number;
  elapsedMs: number;
  groups: ScanGroup[];
  /** On a rescan: the folder's repositories gone from disk. */
  gone?: GoneRepo[];
}

export interface FoundRepos {
  /** Where they came from: folders, and "Sourcetree". */
  places: string[];
  /** `shown`: the path as people read it, from their home folder. */
  repos: { name: string; path: string; shown: string }[];
}

export type LibraryOp =
  | { kind: "addRepos"; entries: AddRepoEntry[] }
  | { kind: "removeRepo"; id: string }
  | { kind: "locateRepo"; id: string; newPath: string }
  | { kind: "moveRepo"; id: string; folderId: string | null; order: number }
  | { kind: "pinRepo"; id: string; pinned: boolean }
  | { kind: "createFolder"; name: string; parentId: string | null }
  | { kind: "renameFolder"; id: string; name: string }
  | { kind: "deleteFolder"; id: string }
  | { kind: "moveFolder"; id: string; parentId: string | null; order: number }
  | { kind: "undo" }
  | { kind: "redo" }
  | { kind: "applyScan"; entries: AddRepoEntry[]; removeIds: string[] };

export type ScanTarget =
  | { kind: "folder"; root: string }
  | { kind: "rescan"; folderId: string };

export interface LibraryCommands {
  library_load: { args: Record<string, never>; result: LibrarySnapshot };
  library_reveal: { args: Record<string, never>; result: null };
  library_find_repos: { args: Record<string, never>; result: FoundRepos };
  library_summaries: { args: { paths: string[] }; result: RepoSummary[] };
  library_mutate: { args: { op: LibraryOp }; result: LibrarySnapshot };
  library_save_tabs: { args: { tabs: OpenTabState }; result: null };
  library_scan: { args: { target: ScanTarget }; result: ScanResult };
  clone_repo: {
    args: { url: string; dest: string; folderPath: string | null; longPaths: boolean; lfsPartial: boolean };
    result: string;
  };
  cancel_clone: { args: Record<string, never>; result: boolean };
  fetch_many: { args: { paths: string[] }; result: RepoSummary[] };
}

export const libraryLoad = () => call("library_load", {});
/** Shows the Library's file in Explorer. */
export const libraryReveal = () => call("library_reveal", {});
/** The repositories already on this PC, for an empty Library. */
export const libraryFindRepos = () => call("library_find_repos", {});
export const librarySummaries = (paths: string[]) => call("library_summaries", { paths });
export const libraryAddRepos = (entries: AddRepoEntry[]) =>
  call("library_mutate", { op: { kind: "addRepos", entries } });
export const libraryRemoveRepo = (id: string) =>
  call("library_mutate", { op: { kind: "removeRepo", id } });
export const libraryLocateRepo = (id: string, newPath: string) =>
  call("library_mutate", { op: { kind: "locateRepo", id, newPath } });
export const libraryMoveRepo = (id: string, folderId: string | null, order: number) =>
  call("library_mutate", { op: { kind: "moveRepo", id, folderId, order } });
export const libraryPinRepo = (id: string, pinned: boolean) =>
  call("library_mutate", { op: { kind: "pinRepo", id, pinned } });
export const libraryCreateFolder = (name: string, parentId: string | null) =>
  call("library_mutate", { op: { kind: "createFolder", name, parentId } });
export const libraryRenameFolder = (id: string, name: string) =>
  call("library_mutate", { op: { kind: "renameFolder", id, name } });
export const libraryDeleteFolder = (id: string) =>
  call("library_mutate", { op: { kind: "deleteFolder", id } });
export const libraryMoveFolder = (id: string, parentId: string | null, order: number) =>
  call("library_mutate", { op: { kind: "moveFolder", id, parentId, order } });
export const librarySaveTabs = (tabs: OpenTabState) => call("library_save_tabs", { tabs });
export const libraryUndo = () => call("library_mutate", { op: { kind: "undo" } });
export const libraryRedo = () => call("library_mutate", { op: { kind: "redo" } });
export const scanFolder = (root: string) => call("library_scan", { target: { kind: "folder", root } });
export const libraryRescanFolder = (folderId: string) =>
  call("library_scan", { target: { kind: "rescan", folderId } });
export const libraryApplyScan = (entries: AddRepoEntry[], removeIds: string[]) =>
  call("library_mutate", { op: { kind: "applyScan", entries, removeIds } });
export const cloneRepo = (url: string, dest: string, folderPath: string | null, longPaths: boolean, lfsPartial = false) =>
  call("clone_repo", { url, dest, folderPath, longPaths, lfsPartial });
export const cancelClone = () => call("cancel_clone", {});
export const fetchMany = (paths: string[]) => call("fetch_many", { paths });
