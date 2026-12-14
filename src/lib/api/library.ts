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

export interface LibraryCommands {
  library_load: { args: Record<string, never>; result: LibrarySnapshot };
  library_reveal: { args: Record<string, never>; result: null };
  library_find_repos: { args: Record<string, never>; result: FoundRepos };
  library_summaries: { args: { paths: string[] }; result: RepoSummary[] };
  library_add_repos: { args: { entries: AddRepoEntry[] }; result: LibrarySnapshot };
  library_remove_repo: { args: { id: string }; result: LibrarySnapshot };
  library_locate_repo: { args: { id: string; newPath: string }; result: LibrarySnapshot };
  library_move_repo: { args: { id: string; folderId: string | null; order: number }; result: LibrarySnapshot };
  library_pin_repo: { args: { id: string; pinned: boolean }; result: LibrarySnapshot };
  library_create_folder: { args: { name: string; parentId: string | null }; result: LibrarySnapshot };
  library_rename_folder: { args: { id: string; name: string }; result: LibrarySnapshot };
  library_delete_folder: { args: { id: string }; result: LibrarySnapshot };
  library_move_folder: { args: { id: string; parentId: string | null; order: number }; result: LibrarySnapshot };
  library_save_tabs: { args: { tabs: OpenTabState }; result: LibrarySnapshot };
  library_undo: { args: Record<string, never>; result: LibrarySnapshot };
  library_redo: { args: Record<string, never>; result: LibrarySnapshot };
  scan_folder: { args: { root: string }; result: ScanResult };
  library_rescan_folder: { args: { folderId: string }; result: ScanResult };
  library_apply_scan: { args: { entries: AddRepoEntry[]; removeIds: string[] }; result: LibrarySnapshot };
  clone_repo: {
    args: { url: string; dest: string; folderPath: string | null; longPaths: boolean; lfsPartial: boolean };
    result: string;
  };
  cancel_clone: { args: Record<string, never>; result: boolean };
  fetch_many: { args: { paths: string[] }; result: RepoSummary[] };
  cancel_fetch_many: { args: Record<string, never>; result: boolean };
}

export const libraryLoad = () => call("library_load", {});
/** Shows the Library's file in Explorer. */
export const libraryReveal = () => call("library_reveal", {});
/** The repositories already on this PC, for an empty Library. */
export const libraryFindRepos = () => call("library_find_repos", {});
export const librarySummaries = (paths: string[]) => call("library_summaries", { paths });
export const libraryAddRepos = (entries: AddRepoEntry[]) => call("library_add_repos", { entries });
export const libraryRemoveRepo = (id: string) => call("library_remove_repo", { id });
export const libraryLocateRepo = (id: string, newPath: string) => call("library_locate_repo", { id, newPath });
export const libraryMoveRepo = (id: string, folderId: string | null, order: number) =>
  call("library_move_repo", { id, folderId, order });
export const libraryPinRepo = (id: string, pinned: boolean) => call("library_pin_repo", { id, pinned });
export const libraryCreateFolder = (name: string, parentId: string | null) =>
  call("library_create_folder", { name, parentId });
export const libraryRenameFolder = (id: string, name: string) => call("library_rename_folder", { id, name });
export const libraryDeleteFolder = (id: string) => call("library_delete_folder", { id });
export const libraryMoveFolder = (id: string, parentId: string | null, order: number) =>
  call("library_move_folder", { id, parentId, order });
export const librarySaveTabs = (tabs: OpenTabState) => call("library_save_tabs", { tabs });
export const libraryUndo = () => call("library_undo", {});
export const libraryRedo = () => call("library_redo", {});
export const scanFolder = (root: string) => call("scan_folder", { root });
export const libraryRescanFolder = (folderId: string) => call("library_rescan_folder", { folderId });
export const libraryApplyScan = (entries: AddRepoEntry[], removeIds: string[]) =>
  call("library_apply_scan", { entries, removeIds });
export const cloneRepo = (url: string, dest: string, folderPath: string | null, longPaths: boolean, lfsPartial = false) =>
  call("clone_repo", { url, dest, folderPath, longPaths, lfsPartial });
export const cancelClone = () => call("cancel_clone", {});
export const fetchMany = (paths: string[]) => call("fetch_many", { paths });
export const cancelFetchMany = () => call("cancel_fetch_many", {});
